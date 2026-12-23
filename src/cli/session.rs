use super::{Config, Kind, WorkingDirectory, events::Decoder, instructions};
use crate::model::{Connection, Dialog, Input, Output};
use async_channel::{Receiver, Sender};
use serde_json::{Value, json};
use std::{process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
};

struct Job {
    input: Input,
    dialog: Dialog,
    output: Sender<Output>,
    cancelled: Receiver<()>,
}

pub struct Session {
    jobs: Sender<Job>,
}

#[derive(Default)]
struct Worker {
    process: Option<Process>,
    legacy: bool,
}

impl Session {
    pub fn prepare(
        config: &Config,
        tools: &[String],
        plugins: &crate::templates::Registry,
    ) -> Option<Self> {
        matches!(config.program.kind, Kind::Codex | Kind::Qwen)
            .then(|| Self::new(config.clone(), tools, plugins))
    }

    pub fn new(config: Config, tools: &[String], plugins: &crate::templates::Registry) -> Self {
        let (jobs, receiver) = async_channel::unbounded::<Job>();
        let prompt = instructions(config.program.kind, tools, plugins);
        std::thread::spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            runtime.block_on(async move {
                let mut worker = Worker {
                    process: Process::spawn(&config).ok(),
                    legacy: false,
                };
                while let Ok(job) = receiver.recv().await {
                    let result = futures_lite::future::or(
                        async {
                            let _ = job.cancelled.recv().await;
                            Err("已中断请求".to_owned())
                        },
                        async {
                            tokio::time::timeout(
                                Duration::from_secs(180),
                                worker.exchange(&config, &prompt, &job),
                            )
                            .await
                            .map_err(|_| "CLI 等待超时，已结束本次会话".to_owned())?
                        },
                    )
                    .await;
                    if result.is_err() {
                        worker.process = None;
                    }
                    let _ = job.output.send(Output::End(result)).await;
                }
            });
        });
        Self { jobs }
    }

    pub fn send(&self, input: Input, dialog: Dialog) -> Connection {
        let (connection, output, cancelled) = Connection::channel();
        if let Err(error) = self.jobs.try_send(Job {
            input,
            dialog,
            output,
            cancelled,
        }) {
            let _ = error
                .into_inner()
                .output
                .try_send(Output::End(Err("CLI 会话已关闭，请重新选择模型".into())));
        }
        connection
    }
}

impl Worker {
    async fn exchange(&mut self, config: &Config, prompt: &str, job: &Job) -> Result<(), String> {
        if self.legacy {
            return job.compatible(config, prompt).await;
        }
        if !self
            .process
            .as_mut()
            .is_some_and(|active| matches!(active.child.try_wait(), Ok(None)))
        {
            job.status("正在启动本机 CLI").await?;
            self.process = Some(Process::spawn(config)?);
        }
        let active = self.process.as_mut().ok_or("CLI 未启动")?;
        let warm = active.sequence > 2;
        if warm {
            job.status("已复用 CLI 会话").await?;
        } else if config.program.kind == Kind::Codex {
            job.status("正在建立 Codex 会话").await?;
            let init =
                tokio::time::timeout(Duration::from_secs(8), active.initialize(config, prompt))
                    .await;
            if !matches!(init, Ok(Ok(()))) {
                self.process = None;
                self.legacy = true;
                return job.compatible(config, prompt).await;
            }
        } else {
            job.status("正在连接 Qwen Code").await?;
        }
        active.sequence += 1;
        active.bytes = 0;
        let input = if warm || job.dialog.is_empty() {
            format!("{}{}", job.dialog.page_hint, job.input.content())
        } else {
            super::conversation(&job.input, &job.dialog)
        };
        match config.program.kind {
            Kind::Codex => {
                let turn = json!({"method":"turn/start","id":active.sequence,"params":{
                "threadId":active.thread,"input":[{"type":"text","text":input}],"effort":"low"}});
                active.write(turn).await?;
            }
            Kind::Qwen => {
                let content = if warm {
                    input
                } else {
                    format!("{prompt}\nUser request:\n{input}")
                };
                active
                    .write(
                        json!({"type":"user","session_id":"default","parent_tool_use_id":null,
                "message":{"role":"user","content":[{"type":"text","text":content}]}}),
                    )
                    .await?;
            }
            _ => return Err("当前 CLI 不支持复用会话".into()),
        }
        job.status("已发送，等待模型响应").await?;
        active.read_turn(config.program.kind, job).await
    }
}

impl Job {
    async fn compatible(&self, config: &Config, prompt: &str) -> Result<(), String> {
        self.status("增量接口不可用，正在使用兼容模式").await?;
        let request = format!(
            "{prompt}\n{}",
            super::conversation(&self.input, &self.dialog)
        );
        super::run(config.clone(), request, self.output.clone()).await
    }

    async fn status(&self, label: &'static str) -> Result<(), String> {
        self.send(Output::Status(label)).await
    }

    async fn send(&self, output: Output) -> Result<(), String> {
        self.output
            .send(output)
            .await
            .map_err(|_| "接收端已关闭".into())
    }
}

struct Process {
    sink: ChildStdin,
    source: BufReader<ChildStdout>,
    child: Child,
    #[cfg(windows)]
    _group: std::os::windows::io::OwnedHandle,
    _directory: WorkingDirectory,
    thread: String,
    sequence: u64,
    bytes: usize,
}

impl Process {
    fn spawn(config: &Config) -> Result<Self, String> {
        let directory = WorkingDirectory::create()?;
        let mut command = Command::new(&config.program.path);
        if config.program.kind == Kind::Codex {
            command.args(["app-server", "--stdio"]);
        } else {
            command.args(["--system-prompt","Answer briefly in the user language. Follow the Convo output format. Do not call tools.",
                "--safe-mode","--approval-mode","plan","--max-tool-calls","0",
                "--chat-recording=false","--input-format","stream-json","--output-format","stream-json",
                "--include-partial-messages"]);
            if !config.model.is_empty() {
                command.arg("--model").arg(&config.model);
            }
        }
        #[cfg(windows)]
        command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .current_dir(&directory.0)
            .spawn()
            .map_err(|_| "无法启动 CLI，请重新扫描")?;
        #[cfg(windows)]
        let group = super::process_group(&child)?;
        Ok(Self {
            sink: child.stdin.take().ok_or("无法打开 CLI 输入")?,
            source: BufReader::new(child.stdout.take().ok_or("无法打开 CLI 输出")?),
            child,
            #[cfg(windows)]
            _group: group,
            _directory: directory,
            thread: String::new(),
            sequence: 2,
            bytes: 0,
        })
    }

    async fn write(&mut self, value: Value) -> Result<(), String> {
        let mut line = value.to_string().into_bytes();
        line.push(b'\n');
        self.sink
            .write_all(&line)
            .await
            .map_err(|_| "CLI 会话已断开，请重新发送")?;
        self.sink
            .flush()
            .await
            .map_err(|_| "无法发送 CLI 请求".to_owned())
    }

    async fn next(&mut self) -> Result<Value, String> {
        const LIMIT: u64 = 2 * 1024 * 1024;
        let mut line = Vec::new();
        loop {
            line.clear();
            let size = (&mut self.source)
                .take(LIMIT + 1)
                .read_until(b'\n', &mut line)
                .await
                .map_err(|_| "CLI 响应读取失败")?;
            if size == 0 {
                return Err("CLI 已退出，请在终端检查登录状态、版本与模型 ID".into());
            }
            self.bytes += size;
            if size as u64 > LIMIT || self.bytes > 16 * 1024 * 1024 {
                return Err("CLI 响应超过大小限制".into());
            }
            let Ok(event) = serde_json::from_slice::<Value>(&line) else {
                continue;
            };
            if let Some(identifier) = event.get("id") {
                if event.get("method").is_some() {
                    self.write(json!({"id":identifier,"error":{"code":-32601,"message":"Unsupported request"}})).await?;
                    continue;
                }
                if event.get("error").is_some() {
                    return Err("CLI 拒绝本次请求，请检查模型和登录状态".into());
                }
            }
            return Ok(event);
        }
    }

    async fn initialize(&mut self, config: &Config, prompt: &str) -> Result<(), String> {
        self.write(json!({"method":"initialize","id":1,"params":{
            "clientInfo":{"name":"convo","version":env!("CARGO_PKG_VERSION")}}}))
            .await?;
        while self.next().await?["id"] != 1 {}
        self.write(json!({"method":"initialized","params":{}}))
            .await?;
        let mut params = json!({"ephemeral":true,"approvalPolicy":"never","sandbox":"read-only",
            "baseInstructions":prompt, "config":{"features.shell_tool":false,"features.multi_agent":false}});
        if !config.model.is_empty() {
            params["model"] = json!(config.model);
        }
        self.write(json!({"method":"thread/start","id":2,"params":params}))
            .await?;
        loop {
            let reply = self.next().await?;
            if reply["id"] == 2 {
                self.thread = reply["result"]["thread"]["id"]
                    .as_str()
                    .ok_or("缺少 CLI 会话编号")?
                    .to_owned();
                return Ok(());
            }
        }
    }

    async fn read_turn(&mut self, kind: Kind, job: &Job) -> Result<(), String> {
        let mut decoder = Decoder::default();
        let mut item_text = String::new();
        let mut active_item = String::new();
        loop {
            let event = self.next().await?;
            let piece = if kind == Kind::Codex {
                let params = &event["params"];
                if params["threadId"]
                    .as_str()
                    .is_some_and(|thread| thread != self.thread)
                {
                    continue;
                }
                match event["method"].as_str().unwrap_or_default() {
                    "turn/started" => {
                        job.status("模型已接收，等待首段文字").await?;
                        continue;
                    }
                    "item/started" if params["item"]["type"] == "webSearch" => {
                        job.status("正在查询公开资料").await?;
                        continue;
                    }
                    "item/agentMessage/delta" => {
                        let delta = params["delta"].as_str().unwrap_or_default();
                        let item = params["itemId"].as_str().unwrap_or_default();
                        if item != active_item {
                            item_text.clear();
                            active_item = item.to_owned();
                        }
                        item_text.push_str(delta);
                        decoder.answer.content(delta)?
                    }
                    "item/completed" if params["item"]["type"] == "agentMessage" => {
                        let item = &params["item"];
                        let text = item["text"].as_str().unwrap_or_default();
                        let tail = if item["id"] == active_item {
                            text.strip_prefix(&item_text).unwrap_or_default()
                        } else {
                            text
                        };
                        let piece = decoder.answer.content(&format!("{tail}\n"))?;
                        item_text.clear();
                        active_item.clear();
                        piece
                    }
                    "turn/completed" => {
                        if params["turn"]["status"] != "completed" {
                            return Err("Codex 未能完成回答，请检查连接和模型权限".into());
                        }
                        break;
                    }
                    "error" if params["willRetry"] == true => {
                        job.status("连接中断，CLI 正在重试").await?;
                        continue;
                    }
                    "error" => return Err("Codex 返回错误，请检查账号、额度和网络".into()),
                    _ => continue,
                }
            } else {
                if event["type"] == "system" && event["subtype"] == "init" {
                    job.status("Qwen 已就绪，等待首段文字").await?;
                }
                decoder.event(kind, &event)?
            };
            if let Some(text) = piece {
                job.send(Output::Chunk(text.into_bytes())).await?;
            }
            if event["type"] == "result" {
                break;
            }
        }
        if let Some(text) = decoder.answer.finish() {
            job.send(Output::Chunk(text.into_bytes())).await?;
        }
        if !decoder.has_output() {
            return Err("CLI 没有返回可显示的内容".into());
        }
        Ok(())
    }
}
