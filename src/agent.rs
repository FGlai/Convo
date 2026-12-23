//! Minimal MCP stdio transport. stdout is reserved for JSON-RPC responses.
//! No sockets or background services are opened. The parent owns the session.
use crate::{
    catalog::CATALOG,
    runtime::{Engine, Owner},
};
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, Read, Write},
    sync::mpsc,
};

const MAX_RPC_BYTES: usize = 2 * 1024 * 1024;
const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const GUIDE: &str = "Call ui_catalog for components and plugins. Use ui_present for one batch, or ui_begin(ordered=true), ui_push(seq=1,2,...), ui_end(lastSeq=N). Follow-ups use mode=append and stable IDs. Poll ui_events(after) for explicit actions, prompts and cancellations. If missed>0 or reset, resync using ui_snapshot. Echo requestId for an action and promptSeq for a prompt. Check ifEpoch before applying delayed results. Never use markup or code. Stop sending on cancellation. Local drafts and local saves stay on the device.";
fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false}})
}

static TOOL_SPECS: std::sync::LazyLock<Value> = std::sync::LazyLock::new(build_tools);

/// Generate a portable host entry from the running executable, without
/// copying any model endpoint, credentials or local tool permissions.
pub fn client_config() -> Result<String, String> {
    let path = std::env::current_exe().map_err(|_| "无法获取程序路径")?;
    let command = path.to_str().ok_or("无法将程序路径表示为 UTF-8")?;
    serde_json::to_string_pretty(&json!({
        "mcpServers":{"convo":{"command":command,"args":["--mcp"]}}
    }))
    .map_err(|e| e.to_string())
}

pub fn tools() -> Value {
    TOOL_SPECS.clone()
}

fn build_tools() -> Value {
    let stream = json!({"type":"integer","minimum":1,"description":"Lease from ui_begin"});
    let mut open = json!({
        "title":{"type":"string","maxLength":80},
        "mode":{"type":"string","enum":["replace","append"],"description":"Default replace for a new UI, append for a promptSeq or action"},
        "ifEpoch":{"type":"integer","minimum":0,"description":"Reject updates after another generation, replacement or cancellation"},
        "promptSeq":{"type":"integer","minimum":1,"description":"Required while a prompt is pending. Echo its event seq."},
        "requestId":{"type":"integer","minimum":1,"description":"Required only for a pending user action"}
    });
    let mut present = open.clone();
    present["ndjson"] = json!({"type":"string","minLength":1,"maxLength":1048576});
    present["message"] = json!({"type":"string","maxLength":300});
    present["ok"] = json!({"type":"boolean"});
    open["ordered"] = json!({"type":"boolean","description":"Require sequential chunks starting at 1 and lastSeq at end"});
    json!({"tools":[
        tool("ui_catalog","List trusted components, examples and the binding contract.",json!({}),&[]),
        tool("ui_begin","Start a cancellable generation in this desktop window. Returns streamId.",open,&[]),
        tool("ui_push","Stream one partial or complete NDJSON chunk. End each node with LF. Duplicate ids update nodes.",
            json!({"streamId":stream,"seq":{"type":"integer","minimum":1},"chunk":{"type":"string","maxLength":1048576}}),&["streamId","chunk"]),
        tool("ui_end","Flush the final line and finish a generation. Optional toast message.",
            json!({"streamId":stream,"lastSeq":{"type":"integer","minimum":0},"ok":{"type":"boolean"},"message":{"type":"string","maxLength":300}}),&["streamId"]),
        tool("ui_present","Send a complete NDJSON batch in one call, including an action response.",present,&["ndjson"]),
        tool("ui_snapshot","Read state. includeNodes also returns declared nodes and, at rest, cross-node issues. Never reads local field drafts.",
            json!({"includeNodes":{"type":"boolean"}}),&[]),
        tool("ui_events","Read up to 64 recent explicit events after a numeric cursor. Pass the returned cursor as after next time.",
            json!({"after":{"type":"integer","minimum":0}}),&[]),
        tool("ui_cancel","Cancel only the matching stream, action or unanswered prompt.",
            json!({"streamId":stream,"requestId":{"type":"integer","minimum":1},"promptSeq":{"type":"integer","minimum":1}}),&[])
    ]})
}

fn args_ok(name: &str, args: &Value) -> Result<(), String> {
    let Some(args) = args.as_object() else {
        return Err("arguments 必须是对象".into());
    };
    let spec = TOOL_SPECS["tools"]
        .as_array()
        .and_then(|s| s.iter().find(|t| t["name"] == name))
        .ok_or("未知工具")?;
    let schema = &spec["inputSchema"];
    for key in schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if !args.contains_key(key) {
            return Err(format!("缺少 {key}"));
        }
    }
    for (k, v) in args {
        let def = &schema["properties"][k];
        let valid = match def["type"].as_str() {
            Some("integer") => v
                .as_u64()
                .is_some_and(|n| n >= def["minimum"].as_u64().unwrap_or_default()),
            Some("boolean") => v.is_boolean(),
            Some("string") => v.as_str().is_some_and(|s| {
                let size = s.chars().count() as u64;
                (def["minLength"].as_u64().unwrap_or_default()
                    ..=def["maxLength"].as_u64().unwrap_or(u64::MAX))
                    .contains(&size)
                    && def["enum"].as_array().is_none_or(|a| a.contains(v))
            }),
            _ => false,
        };
        if !valid {
            return Err(format!("参数 {k} 无效"));
        }
    }
    Ok(())
}

pub fn call(engine: &mut Engine, name: &str, args: &Value) -> Result<Value, String> {
    args_ok(name, args)?;
    let id = args["streamId"].as_u64();
    let request = args["requestId"].as_u64();
    let prompt = args["promptSeq"].as_u64();
    let ok = args["ok"].as_bool().unwrap_or(true);
    let message = args["message"].as_str().unwrap_or_default();
    match name {
        "ui_catalog" => {
            return Ok(json!({
                "protocol":{"version":2,"format":"NDJSON, one node per line","node":{"id":"unique-id","parentId":null,"type":"text","props":{"text":"Hello"}},
                    "containers":["row","card"],"maxDepth":crate::stream::MAX_DEPTH,"maxNodes":crate::stream::MAX_NODES,"maxLineBytes":crate::stream::MAX_LINE,
                    "events":["prompt","action","cancel"],"eventCapacity":crate::runtime::EVENT_LIMIT,
                    "states":["ready","streaming","paused","waiting","done","failed","stopped"],
                    "waitingFor":["prompt","action","confirmation","localSave",null],
                    "diagnostics":"After ui_end or ui_present, call ui_snapshot(includeNodes=true) to read issues. Repair a node with mode=append and the same id.",
                    "ordering":{"optIn":"ordered","firstSeq":1,"retry":"identical last fragment","end":"lastSeq"},
                    "updates":"Same id replaces the full node and retains its descendants, sibling position and compatible local bindings. Child nodes may arrive before a container. Unresolved parents are reported at stream end.",
                    "input":"field with bind /path and optional value. A button's context maps payload keys to @path:/path or literals. Use confirm for confirmation text. save_local_form is reserved for local storage. Other actions go to ui_events.",
                    "generation":GUIDE, "interfaces":crate::templates::GENERATION_GUIDE},
                "templates":serde_json::from_str::<Value>(include_str!("../assets/components.json")).map_err(|e|e.to_string())?,
                "plugins":engine.stream.plugins.manifest(),
                "count":CATALOG.len()
            }));
        }
        "ui_begin" | "ui_present" => {
            if args["ifEpoch"]
                .as_u64()
                .is_some_and(|epoch| epoch != engine.epoch)
            {
                return Err("此响应已过期，请重新读取 ui_snapshot".into());
            }
            if prompt != engine.pending_prompt() || (prompt.is_some() && request.is_some()) {
                return Err("请携带当前指令的 promptSeq，已取消或已处理的指令不能重放".into());
            }
            let replace = args["mode"]
                .as_str()
                .map_or(request.is_none() && prompt.is_none(), |mode| {
                    mode == "replace"
                });
            let id = engine.begin_stream(
                Owner::Mcp,
                args["title"]
                    .as_str()
                    .unwrap_or(if replace { "Agent" } else { "" }),
                replace,
                request,
                args["ordered"].as_bool().unwrap_or(false),
            )?;
            if name == "ui_present" {
                engine
                    .external_chunk(id, args["ndjson"].as_str().unwrap_or_default().as_bytes())?;
                engine.end_external(id, ok, message)?;
            }
        }
        "ui_push" => engine.push_fragment(
            id.ok_or("缺少 streamId")?,
            args["seq"].as_u64(),
            args["chunk"].as_str().unwrap_or_default().as_bytes(),
        )?,
        "ui_end" => engine.end_stream(
            id.ok_or("缺少 streamId")?,
            args["lastSeq"].as_u64(),
            ok,
            message,
        )?,
        "ui_cancel" => {
            if !engine.can_stop()
                || engine.saving_locally()
                || (id.is_none() && request.is_none() && prompt.is_none())
                || prompt.is_some() && engine.pending_prompt() != prompt
                || id.is_some() && engine.external_id() != id
                || request.is_some() && engine.busy.as_ref().map(|b| b.request_id) != request
            {
                return Err("取消目标不存在或已过期".into());
            }
            engine.interrupt();
        }
        "ui_snapshot" => {
            return Ok(engine.snapshot(args["includeNodes"].as_bool().unwrap_or_default()));
        }
        "ui_events" => return Ok(engine.events_after(args["after"].as_u64().unwrap_or_default())),
        _ => return Err("未知工具".into()),
    }
    Ok(engine.snapshot(false))
}

pub struct Command {
    pub name: String,
    pub args: Value,
    pub reply: mpsc::SyncSender<Result<Value, String>>,
}
pub type Port = async_channel::Sender<Command>;

fn rpc_error(id: Value, code: i64, msg: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":msg}})
}

#[derive(Default)]
pub struct Mcp {
    initialized: bool,
}

impl Mcp {
    pub fn dispatch(
        &mut self,
        msg: Value,
        invoke: &mut impl FnMut(&str, &Value) -> Result<Value, String>,
    ) -> Option<Value> {
        let id = msg["id"].clone();
        if msg.get("id").is_some() && !(id.is_string() || id.is_i64() || id.is_u64()) {
            return Some(rpc_error(Value::Null, -32600, "Invalid request id"));
        }
        if msg["jsonrpc"] != "2.0" || !msg["method"].is_string() {
            return Some(rpc_error(id, -32600, "Invalid Request"));
        }
        let method = msg["method"].as_str()?;
        msg.get("id")?;
        let params = &msg["params"];
        let result = match method {
            "initialize" => {
                let Some(version) = params["protocolVersion"].as_str() else {
                    return Some(rpc_error(id, -32602, "Missing protocolVersion"));
                };
                self.initialized = true;
                let version = if VERSIONS.contains(&version) {
                    version
                } else {
                    VERSIONS[0]
                };
                json!({"protocolVersion":version,"serverInfo":{"name":"convo","version":env!("CARGO_PKG_VERSION")},
                    "capabilities":{"tools":{"listChanged":false}},"instructions":GUIDE})
            }
            "ping" => json!({}),
            _ if !self.initialized => return Some(rpc_error(id, -32002, "Initialize first")),
            "tools/list" => tools(),
            "tools/call" => {
                let Some(name) = params["name"].as_str() else {
                    return Some(rpc_error(id, -32602, "Missing tool name"));
                };
                if !TOOL_SPECS["tools"]
                    .as_array()?
                    .iter()
                    .any(|t| t["name"] == name)
                {
                    return Some(rpc_error(id, -32602, "Unknown tool"));
                }
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                match invoke(name, &args) {
                    Ok(value) => {
                        json!({"content":[{"type":"text","text":value.to_string()}],"structuredContent":value,"isError":false})
                    }
                    Err(e) => json!({"content":[{"type":"text","text":e}],"isError":true}),
                }
            }
            _ => return Some(rpc_error(id, -32601, "Method not found")),
        };
        Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
    }
}

pub fn serve(
    input: impl BufRead,
    mut output: impl Write,
    mut invoke: impl FnMut(&str, &Value) -> Result<Value, String>,
) -> io::Result<()> {
    let mut mcp = Mcp::default();
    let mut input = input;
    loop {
        let mut line = Vec::new();
        let n = std::io::Read::by_ref(&mut input)
            .take(MAX_RPC_BYTES as u64 + 1)
            .read_until(b'\n', &mut line)?;
        if n == 0 {
            break;
        }
        let reply = if n > MAX_RPC_BYTES {
            if !line.ends_with(b"\n") {
                input.skip_until(b'\n')?;
            }
            Some(rpc_error(Value::Null, -32600, "Frame exceeds 2 MiB"))
        } else if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        } else {
            match serde_json::from_slice(&line) {
                Ok(msg) => mcp.dispatch(msg, &mut invoke),
                Err(_) => Some(rpc_error(Value::Null, -32700, "Parse error")),
            }
        };
        if let Some(reply) = reply {
            serde_json::to_writer(&mut output, &reply)?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
    }
    Ok(())
}

pub fn start(port: Port) {
    std::thread::spawn(move || {
        let result = serve(io::stdin().lock(), io::stdout().lock(), |name, args| {
            let (reply, receiver) = mpsc::sync_channel(1);
            port.send_blocking(Command {
                name: name.into(),
                args: args.clone(),
                reply,
            })
            .map_err(|_| "窗口已关闭")?;
            receiver.recv().map_err(|_| "桌面操作已取消")?
        });
        if let Err(e) = result {
            eprintln!("MCP stdio: {e}")
        }
        port.close();
    });
}
