mod events;
mod session;
pub use session::Session;

use crate::model::{self, Connection, Dialog, Input, Output};
use serde::Serialize;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::Command,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Codex,
    Qwen,
    Claude,
    Gemini,
    Ollama,
}

impl Kind {
    const ALL: [Self; 5] = [
        Self::Codex,
        Self::Qwen,
        Self::Claude,
        Self::Gemini,
        Self::Ollama,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Qwen => "qwen",
            Self::Claude => "claude",
            Self::Gemini => "gemini",
            Self::Ollama => "ollama",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Codex => "Codex CLI",
            Self::Qwen => "Qwen Code",
            Self::Claude => "Claude Code",
            Self::Gemini => "Gemini CLI",
            Self::Ollama => "Ollama",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Installed {
    pub kind: Kind,
    pub path: PathBuf,
}

pub fn discover() -> Vec<Installed> {
    let mut directories = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|path| path.is_absolute())
        .collect::<Vec<_>>();
    for (base, suffixes) in [
        (
            "LOCALAPPDATA",
            &[
                "OpenAI/Codex/bin",
                "qwen-code/bin",
                "Programs/Ollama",
                "Microsoft/WinGet/Links",
            ][..],
        ),
        ("APPDATA", &["npm"][..]),
        (
            "USERPROFILE",
            &[".local/bin", ".bun/bin", ".claude/local", "scoop/shims"][..],
        ),
        ("ProgramFiles", &["nodejs", "Ollama"][..]),
    ] {
        if let Some(root) = env::var_os(base)
            .map(PathBuf::from)
            .filter(|root| root.is_absolute())
        {
            for suffix in suffixes {
                let directory = root.join(suffix);
                if !directories.contains(&directory) {
                    directories.push(directory);
                }
            }
        }
    }
    discover_in(&directories)
}

fn discover_in(directories: &[PathBuf]) -> Vec<Installed> {
    let suffixes = if cfg!(windows) {
        &[".exe", ".cmd", ".bat"][..]
    } else {
        &[""][..]
    };
    Kind::ALL
        .into_iter()
        .filter_map(|kind| {
            directories.iter().find_map(|directory| {
                suffixes.iter().find_map(|suffix| {
                    let path = directory.join(format!("{}{suffix}", kind.id()));
                    path.is_file().then_some(Installed { kind, path })
                })
            })
        })
        .collect()
}

#[derive(Clone, Debug)]
pub struct Config {
    pub program: Installed,
    pub model: String,
}

impl Config {
    pub fn new(program: Installed, model: &str) -> Result<Self, String> {
        let model = model.trim();
        if model.is_empty() && program.kind == Kind::Ollama {
            return Err("请填写 Ollama 已安装的模型名，例如 qwen3:8b".into());
        }
        if model.len() > 128
            || model.starts_with('-')
            || !model
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._:/@+-".contains(&byte))
        {
            return Err("请填写有效的 CLI 模型 ID，不能包含参数、空格或命令".into());
        }
        if !program.path.is_absolute() || !program.path.is_file() {
            return Err("CLI 文件已不可用，请重新扫描".into());
        }
        Ok(Self {
            program,
            model: model.to_owned(),
        })
    }

    pub fn title(&self) -> String {
        let label = self.program.kind.label();
        if self.model.is_empty() {
            label.to_owned()
        } else {
            format!("{label} · {}", self.model)
        }
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.program.path);
        match self.program.kind {
            Kind::Codex => {
                command.args([
                    "exec",
                    "--skip-git-repo-check",
                    "--ephemeral",
                    "--color",
                    "never",
                    "--sandbox",
                    "read-only",
                    "--json",
                ]);
            }
            Kind::Claude => {
                command.args([
                    "-p",
                    "--output-format",
                    "stream-json",
                    "--verbose",
                    "--include-partial-messages",
                    "--tools",
                    "",
                    "--no-session-persistence",
                ]);
            }
            Kind::Qwen => {
                command.args([
                    "--safe-mode",
                    "--approval-mode",
                    "plan",
                    "--max-tool-calls",
                    "0",
                    "--chat-recording=false",
                    "--output-format",
                    "stream-json",
                    "--include-partial-messages",
                    "-p",
                    "Answer the user's request.",
                ]);
            }
            Kind::Gemini => {
                command.args([
                    "--approval-mode",
                    "plan",
                    "--output-format",
                    "stream-json",
                    "-p",
                    "Answer the user's request.",
                ]);
            }
            Kind::Ollama => {
                command.arg("run");
            }
        }
        if !self.model.is_empty() {
            if self.program.kind != Kind::Ollama {
                command.arg("--model");
            }
            command.arg(&self.model);
        }
        if self.program.kind == Kind::Codex {
            command.arg("-");
        }
        #[cfg(windows)]
        command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        command
    }
}

fn instructions(kind: Kind, tools: &[String], plugins: &crate::templates::Registry) -> String {
    let format = if kind == Kind::Qwen {
        "For UI only, begin with a line containing ```ndjson and finish with ``` on its own line."
    } else {
        "No fences."
    };
    let mut prompt = String::from(
        r#"Respond in the user's language. Answer factual questions directly and concisely. Never substitute a form, mock data or a request to paste records for an answer. For current facts use public search if available and name the source and time. If unavailable, state exactly what is missing. No shell, file access, agents or side effects.
For simple questions respond with plain text. For a requested UI or a data report stream UTF-8 NDJSON with one complete node per line. Start immediately. No array or explanatory prefix. Example:
{"id":"answer","parentId":null,"type":"text","props":{"text":"Answer here","variant":"agent"}}
{"id":"details","parentId":null,"type":"card","props":{"title":"Details"}}
Only card(title,subtitle) and row(cols) can be parents. Types and properties: text(text), metric(label,value as string,delta), progress(label,value 0..100), chart(data:[{label,value}],unit), table(columns:[strings],rows:[arrays]), list(items:[strings]), alert(message,tone), field(label,bind:/key,inputType:input|textarea|select|number,options), toggle(label,bind:/key,value:boolean), button(label,actionId,context:{name:"@path:/key"},confirm). For follow-ups, emit only the requested changes. CURRENT PAGE enables remove and move operations for editing existing components, including cutting prose or restructuring sections. Use them to delete obsolete items. Preserve unrelated fields, controls and data views. For questions about an existing interface answer concisely in plain text. For JSON actions emit only added or changed nodes. For FULL PAGE REDESIGN, emit the complete new page. Reuse IDs and bindings for updates, and use distinct ones for new fields."#,
    );
    prompt.push(' ');
    prompt.push_str(format);
    prompt.push_str(&format!(
        "\n{}\nAvailable plugins: {}",
        crate::templates::GENERATION_GUIDE,
        plugins.manifest()
    ));
    if !tools.is_empty() {
        prompt.push_str(&format!(
            " Available tools through confirmed UI buttons only: {}. Use actionId mcp:NAME.",
            tools.join(", ")
        ));
    }
    prompt
}

fn conversation(input: &Input, dialog: &Dialog) -> String {
    let messages = dialog
        .history()
        .chain(std::iter::once(serde_json::json!({
            "role":"user", "content":input.content()
        })))
        .collect();
    format!(
        "{}The conversation follows as JSON.\n{}\n",
        dialog.page_hint,
        serde_json::Value::Array(messages)
    )
}

pub fn connect(config: Config, input: Input, dialog: Dialog, tools: Vec<String>) -> Connection {
    model::produce(move |output| async move {
        let request = format!(
            "{}\n{}",
            instructions(config.program.kind, &tools, &dialog.plugins),
            conversation(&input, &dialog)
        );
        tokio::time::timeout(Duration::from_secs(180), run(config, request, output))
            .await
            .map_err(|_| "CLI 响应超时，已停止进程")?
    })
}

struct WorkingDirectory(PathBuf);

impl WorkingDirectory {
    fn create() -> Result<Self, String> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = env::temp_dir();
        for _ in 0..32 {
            let next = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = root.join(format!("convo-cli-{}-{next}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(_) => break,
            }
        }
        Err("无法创建 CLI 临时工作目录".into())
    }
}

impl Drop for WorkingDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir(&self.0);
    }
}

#[cfg(windows)]
fn process_group(
    child: &tokio::process::Child,
) -> Result<std::os::windows::io::OwnedHandle, String> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::JobObjects::*;
    let process = child.raw_handle().ok_or("无法管理 CLI 进程")?;
    unsafe {
        let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if handle.is_null() {
            return Err("无法创建 CLI 任务".into());
        }
        let job = OwnedHandle::from_raw_handle(handle);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of_val(&limits) as u32,
        ) == 0
            || AssignProcessToJobObject(job.as_raw_handle(), process) == 0
        {
            return Err("无法跟踪 CLI 子进程，请检查系统权限".into());
        }
        Ok(job)
    }
}

async fn run(
    config: Config,
    request: String,
    output: async_channel::Sender<Output>,
) -> Result<(), String> {
    let config = Config::new(config.program, &config.model)?;
    let kind = config.program.kind;
    let label = kind.label();
    let directory = WorkingDirectory::create()?;
    let mut child = config
        .command()
        .current_dir(Path::new(&directory.0))
        .spawn()
        .map_err(|_| format!("无法启动 {label}，请重新扫描或检查安装"))?;
    #[cfg(windows)]
    let _group = process_group(&child)?;
    let mut input = child.stdin.take().ok_or("无法打开 CLI 输入")?;
    let mut reader = BufReader::new(child.stdout.take().ok_or("无法打开 CLI 输出")?);
    let _ = output
        .send(Output::Status("CLI 已启动，正在发送指令"))
        .await;
    let output_status = output.clone();
    let send = async move {
        input
            .write_all(request.as_bytes())
            .await
            .map_err(|_| format!("{label} 未接收指令，请检查 CLI 登录和版本"))?;
        drop(input);
        let _ = output_status
            .send(Output::Status("指令已发送，等待模型返回"))
            .await;
        Ok::<_, String>(())
    };
    let receive = async {
        if kind == Kind::Ollama {
            return read_ollama(&mut reader, &output).await;
        }
        let mut decoder = events::Decoder::default();
        let mut buffer = Vec::new();
        let mut total = 0;
        loop {
            buffer.clear();
            let count = (&mut reader)
                .take(2 * 1024 * 1024 + 1)
                .read_until(b'\n', &mut buffer)
                .await
                .map_err(|_| "无法读取 CLI 响应")?;
            if count == 0 {
                break;
            }
            total += count;
            if count > 2 * 1024 * 1024 || total > 16 * 1024 * 1024 {
                return Err("CLI 响应超过大小限制".to_owned());
            }
            if let Some(text) = decoder.decode(kind, &buffer)? {
                output
                    .send(Output::Chunk(text.into_bytes()))
                    .await
                    .map_err(|_| "接收端已关闭")?;
            }
        }
        if let Some(text) = decoder.answer.finish() {
            output
                .send(Output::Chunk(text.into_bytes()))
                .await
                .map_err(|_| "接收端已关闭")?;
        }
        Ok(decoder.has_output())
    };
    let (_, received) = futures_lite::future::try_zip(send, receive).await?;
    let status = child.wait().await.map_err(|_| "无法获取 CLI 退出状态")?;
    if !status.success() {
        return Err(format!(
            "{label} 运行失败（{}），请检查登录状态、版本和模型 ID",
            status.code().unwrap_or(-1)
        ));
    }
    if !received {
        return Err(format!("{label} 未返回界面内容，请检查 CLI 登录和模型设置"));
    }
    Ok(())
}

async fn read_ollama(
    reader: &mut (impl tokio::io::AsyncRead + Unpin),
    output: &async_channel::Sender<Output>,
) -> Result<bool, String> {
    let mut answer = model::Answer::default();
    let mut buffer = [0u8; 4096];
    let mut pending = 0;
    let mut total = 0;
    loop {
        let count = reader
            .read(&mut buffer[pending..])
            .await
            .map_err(|_| "无法读取 Ollama 响应")?;
        if count == 0 {
            if pending > 0 {
                return Err("Ollama 响应末尾的 UTF-8 字符不完整".into());
            }
            break;
        }
        total += count;
        if total > 16 * 1024 * 1024 {
            return Err("Ollama 响应超过大小限制".into());
        }
        let available = pending + count;
        let valid = match std::str::from_utf8(&buffer[..available]) {
            Ok(text) => text,
            Err(error) if error.error_len().is_none() => {
                std::str::from_utf8(&buffer[..error.valid_up_to()])
                    .map_err(|_| "Ollama 输出编码无效")?
            }
            Err(_) => return Err("Ollama 输出需要 UTF-8 编码".into()),
        };
        if let Some(piece) = answer.content(valid)? {
            output
                .send(Output::Chunk(piece.into_bytes()))
                .await
                .map_err(|_| "接收端已关闭")?;
        }
        let consumed = valid.len();
        pending = available - consumed;
        buffer.copy_within(consumed..available, 0);
    }
    if let Some(piece) = answer.finish() {
        output
            .send(Output::Chunk(piece.into_bytes()))
            .await
            .map_err(|_| "接收端已关闭")?;
    }
    Ok(answer.has_output())
}
