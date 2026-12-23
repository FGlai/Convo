//! Opt-in stdio MCP client. A local configuration selects one trusted executable,
//! fixed arguments and allowed names. Nodes cannot specify executables, command
//! arguments or environment variables. Each confirmed call owns a child process.
use crate::{
    actions::Request,
    model::{self, Connection, Output},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{ChildStdin, ChildStdout, Command},
};

const MAX_FRAME: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ToolConfig {
    pub command: PathBuf,
    #[serde(default)]
    pub args: Vec<String>,
    pub allowed_tools: Vec<String>,
    #[serde(default = "default_timeout")]
    pub timeout_seconds: u64,
    #[serde(default)]
    pub pass_env: Vec<String>,
    #[serde(skip)]
    directory: PathBuf,
}
fn default_timeout() -> u64 {
    30
}

impl ToolConfig {
    pub fn load(path: &Path) -> Result<Self, String> {
        let data = std::fs::read_to_string(path).map_err(|_| "无法读取 MCP 工具配置")?;
        if data.len() > 64 * 1024 {
            return Err("MCP 工具配置超过 64 KiB".into());
        }
        let mut cfg: Self = serde_json::from_str(data.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("MCP 工具配置无效 · 第 {} 行", e.line()))?;
        cfg.directory = path
            .canonicalize()
            .map_err(|_| "无法确定 MCP 工作目录")?
            .parent()
            .ok_or("需要配置文件")?
            .to_owned();
        cfg.validate()?;
        Ok(cfg)
    }
    fn validate(&self) -> Result<(), String> {
        if !self.command.is_absolute() || !self.command.is_file() {
            return Err("MCP command 需要可信的可执行文件绝对路径".into());
        }
        #[cfg(windows)]
        if !self
            .command
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        {
            return Err("Windows 请指定可信的 .exe 文件".into());
        }
        if !(1..=300).contains(&self.timeout_seconds) {
            return Err("MCP 工具超时范围为 1 至 300 秒".into());
        }
        if self.allowed_tools.is_empty()
            || self.allowed_tools.len() > 64
            || !self.allowed_tools.iter().all(|name| {
                (1..=128).contains(&name.len())
                    && name
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"-._".contains(&c))
            })
        {
            return Err("allowedTools 应列出 1 至 64 个允许调用的工具名".into());
        }
        if self
            .pass_env
            .iter()
            .any(|k| k.is_empty() || !k.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'))
        {
            return Err("passEnv 需要环境变量名".into());
        }
        Ok(())
    }
}

pub fn connect(config: ToolConfig, req: Request) -> Connection {
    model::produce(move |out| async move {
        let name = req
            .action_id
            .strip_prefix("mcp:")
            .ok_or("缺少 mcp: 动作前缀")?;
        config.validate()?;
        if !config.allowed_tools.iter().any(|v| v == name) {
            return Err("MCP 工具未获允许".into());
        }
        let deadline = Duration::from_secs(config.timeout_seconds);
        tokio::time::timeout(deadline, run(config, name, &req, &out))
            .await
            .map_err(|_| "MCP 工具超时")?
    })
}

struct Pipe {
    sink: ChildStdin,
    source: BufReader<ChildStdout>,
}
impl Pipe {
    async fn send(&mut self, frame: Value) -> Result<(), String> {
        let mut data = frame.to_string().into_bytes();
        if data.len() >= MAX_FRAME {
            return Err("MCP 请求过大".into());
        }
        data.push(b'\n');
        self.sink
            .write_all(&data)
            .await
            .map_err(|_| "无法写入 MCP 子进程")?;
        self.sink
            .flush()
            .await
            .map_err(|_| "MCP 子进程连接关闭".to_string())
    }
    async fn request(&mut self, id: u64, method: &str, params: Value) -> Result<Value, String> {
        self.send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))
            .await?;
        loop {
            let mut line = Vec::new();
            let n = (&mut self.source)
                .take(MAX_FRAME as u64 + 1)
                .read_until(b'\n', &mut line)
                .await
                .map_err(|_| "无法读取工具响应")?;
            if n == 0 {
                return Err("MCP 子进程在回应前退出".into());
            }
            if n > MAX_FRAME {
                return Err("单条 MCP 响应超过 2 MiB".into());
            }
            if line.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            let mut frame: Value =
                serde_json::from_slice(&line).map_err(|_| "MCP 响应不是有效 JSON")?;
            if frame["jsonrpc"] != "2.0" {
                return Err("MCP 响应协议错误".into());
            }
            if let Some(incoming) = frame["method"].as_str() {
                if let Some(token) = frame.get("id") {
                    let reply = if incoming == "ping" {
                        json!({"jsonrpc":"2.0","id":token,"result":{}})
                    } else {
                        json!({"jsonrpc":"2.0","id":token,"error":{"code":-32601,"message":"Unsupported client method"}})
                    };
                    self.send(reply).await?;
                }
                continue;
            }
            if frame["id"] != id || frame.get("error").is_some() || !frame["result"].is_object() {
                return Err(format!("MCP {method} 调用失败"));
            }
            return Ok(frame["result"].take());
        }
    }
}

async fn run(
    config: ToolConfig,
    name: &str,
    req: &Request,
    out: &async_channel::Sender<Output>,
) -> Result<(), String> {
    let mut command = Command::new(&config.command);
    command
        .args(&config.args)
        .current_dir(&config.directory)
        .env_clear()
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    let system = [
        "PATH",
        "SYSTEMROOT",
        "WINDIR",
        "TEMP",
        "TMP",
        "LANG",
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "HOME",
    ];
    for k in system
        .into_iter()
        .chain(config.pass_env.iter().map(String::as_str))
    {
        if let Some(v) = std::env::var_os(k) {
            command.env(k, v);
        }
    }
    let mut child = command.spawn().map_err(|_| "无法启动配置的 MCP 工具进程")?;
    let mut pipe = Pipe {
        sink: child.stdin.take().ok_or("无 stdin")?,
        source: BufReader::new(child.stdout.take().ok_or("无 stdout")?),
    };
    let init = pipe
        .request(
            1,
            "initialize",
            json!({"protocolVersion":"2025-11-25","capabilities":{},
        "clientInfo":{"name":"convo","version":env!("CARGO_PKG_VERSION")}}),
        )
        .await?;
    if !matches!(
        init["protocolVersion"].as_str(),
        Some("2025-11-25" | "2025-06-18" | "2025-03-26" | "2024-11-05")
    ) || !init["capabilities"]["tools"].is_object()
    {
        return Err("服务未协商可用的 MCP 工具能力".into());
    }
    pipe.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
        .await?;
    let mut params = json!({});
    let mut found = false;
    for page in 2..=17 {
        let index = pipe.request(page, "tools/list", params).await?;
        if index["tools"]
            .as_array()
            .is_some_and(|a| a.iter().any(|t| t["name"] == name))
        {
            found = true;
            break;
        }
        let Some(cursor) = index["nextCursor"].as_str() else {
            break;
        };
        params = json!({"cursor":cursor});
    }
    if !found {
        return Err("MCP 服务未提供这个工具".into());
    }
    let result = pipe
        .request(
            18,
            "tools/call",
            json!({"name":name,"arguments":req.payload}),
        )
        .await?;
    drop(pipe);
    // Give well-behaved servers a chance to exit on EOF. kill_on_drop also
    // covers cancellation, broken pipes and a process that won't stop.
    let _ = tokio::time::timeout(Duration::from_millis(180), child.wait()).await;
    if result["isError"] == true {
        return Err(format!("MCP 工具 {name} 返回失败"));
    }
    let content = result["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|block| block["type"] == "text")
        .filter_map(|block| block["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    // Only explicit structured output is treated as UI. Plain tool text
    // remains inert, even when it happens to be serialized JSON or markup.
    let lines = if let Some(raw) = result["structuredContent"]["ndjson"].as_str() {
        raw.to_owned()
    } else {
        let text = if content.trim().is_empty() {
            if let Some(structured) = result.get("structuredContent") {
                structured.to_string()
            } else {
                format!("{name} 已完成")
            }
        } else {
            content
        };
        json!({"id":format!("tool-{}",req.request_id),"parentId":null,"type":"text","props":{"text":text,"variant":"agent"}}).to_string()
    };
    if lines.trim().is_empty() {
        return Err("MCP 工具返回空节点".into());
    }
    for part in lines.as_bytes().chunks(8192) {
        out.send(Output::Chunk(part.to_vec()))
            .await
            .map_err(|_| "窗口已关闭")?;
    }
    Ok(())
}
