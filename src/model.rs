//! Opt-in, OpenAI-compatible chat-completions adapter. The default demo and MCP
//! transport never touch this code path or read credential environment variables.
use crate::actions::Request;
use reqwest::{
    Client, StatusCode, Url,
    header::{AUTHORIZATION, HeaderValue},
    redirect::Policy,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};
mod answer;
mod edit;
mod form;
mod outline;
pub(crate) use answer::Answer;
pub use edit::PageEdit;

pub const DEEPSEEK_HOST: &str = "api.deepseek.com";
pub const DEEPSEEK_ENDPOINT: &str = "https://api.deepseek.com/chat/completions";

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Config {
    pub endpoint: String,
    pub model: String,
    #[serde(default)]
    pub api_key_env: String,
    #[serde(default = "timeout")]
    pub timeout_seconds: u64,
}
fn timeout() -> u64 {
    90
}
impl Config {
    pub fn load(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read_to_string(path).map_err(|_| "无法读取模型配置文件")?;
        let config: Self = serde_json::from_str(bytes.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("模型配置格式有误 · 第 {} 行", e.line()))?;
        config.validate()?;
        Ok(config)
    }
    pub fn validate(&self) -> Result<Url, String> {
        let mut url = Url::parse(&self.endpoint).map_err(|_| "请填写完整的模型接口地址")?;
        let local = url
            .host_str()
            .is_some_and(|host| matches!(host, "localhost" | "127.0.0.1" | "[::1]"));
        if !(url.scheme() == "https" || (url.scheme() == "http" && local))
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err("使用 HTTPS 或本机 HTTP 接口，地址中不要包含凭据、参数或片段".into());
        }
        if self.model.trim().is_empty()
            || self.model.len() > 256
            || self.model.chars().any(char::is_control)
        {
            return Err("模型名称无效".into());
        }
        if self.api_key_env.len() > 128
            || !self
                .api_key_env
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return Err("apiKeyEnv 需要环境变量名，请勿填写密钥".into());
        }
        if !(1..=600).contains(&self.timeout_seconds) {
            return Err("超时范围为 1 至 600 秒".into());
        }
        if url.host_str() == Some(DEEPSEEK_HOST)
            && url.port().is_none()
            && matches!(url.path(), "/" | "/v1" | "/v1/")
        {
            url.set_path("/chat/completions");
        }
        Ok(url)
    }
    fn payload(&self, input: &Input, dialog: &Dialog, tools: &[String]) -> Value {
        json!({"model":self.model,"stream":true,"messages":messages(input, dialog, tools)})
    }
}

fn messages(input: &Input, dialog: &Dialog, tools: &[String]) -> Vec<Value> {
    let mut system = format!(
        "Answer in the user's language. For simple questions give a direct, concise plain text answer. Never replace the answer with a form or fabricated data. When current data is unavailable say what is missing. For a requested UI or report, output UTF-8 NDJSON. Each line must be a single JSON node with exactly id (unique nonempty string), parentId (container id or null), type, props (object). No array, comments, fences, code or HTML. Emit the first useful node immediately. Only card and row may have children. Keep nesting shallow. Use a field's value for defaults and bind to /name. A button actionId names the next turn, context explicitly maps keys to @path:/name or constants. Use confirm for any submission. For follow-ups, emit only the requested changes. CURRENT PAGE enables remove and move operations for editing existing components, including cutting prose or restructuring sections. Use them to delete obsolete items. Preserve unrelated fields, controls and data views. For questions about an existing interface answer concisely in plain text. For JSON actions emit only added or changed nodes. For FULL PAGE REDESIGN, emit the complete new page. Reuse existing IDs and field bindings when updating those nodes. Use distinct IDs and bindings for newly added fields. Never claim real-world execution. Templates with supported types and props:\n{}",
        include_str!("../assets/components.json")
    );
    system.push_str(&format!(
        "\n{}\nAvailable plugins: {}",
        crate::templates::GENERATION_GUIDE,
        dialog.plugins.manifest()
    ));
    system.push_str(&dialog.page_hint);
    if !tools.is_empty() {
        system.push_str(&format!("\nFor an explicitly requested MCP tool, create a button with actionId mcp:NAME and context containing its arguments. Available names: {}. The user must confirm, never claim execution.",tools.join(", ")));
    }
    let mut messages = vec![json!({"role":"system","content":system})];
    messages.extend(dialog.history());
    messages.push(json!({"role":"user","content":input.content()}));
    messages
}

#[derive(Clone, Debug)]
pub struct ApiProvider {
    config: Config,
    authorization: Option<HeaderValue>,
}

impl From<Config> for ApiProvider {
    fn from(config: Config) -> Self {
        Self {
            config,
            authorization: None,
        }
    }
}

impl ApiProvider {
    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn for_session(
        mut config: Config,
        key: &str,
        previous: Option<&Self>,
    ) -> Result<Self, String> {
        let authorization = if !key.is_empty() {
            let mut value =
                HeaderValue::from_str(&format!("Bearer {key}")).map_err(|_| "API 密钥格式无效")?;
            value.set_sensitive(true);
            config.api_key_env.clear();
            Some(value)
        } else if config.api_key_env.is_empty() {
            previous
                .filter(|previous| previous.config.endpoint == config.endpoint)
                .and_then(|previous| previous.authorization.clone())
        } else {
            None
        };
        Ok(Self {
            config,
            authorization,
        })
    }

    pub fn has_session_key(&self) -> bool {
        self.authorization.is_some()
    }

    fn connect(self, input: Input, dialog: Dialog, tools: Vec<String>) -> Connection {
        produce(move |out| async move { request(self, input, dialog, tools, &out).await })
    }
}

#[derive(Clone, Debug)]
pub enum Provider {
    Api(ApiProvider),
    Cli(crate::cli::Config),
}

impl Provider {
    /// A stable identity for matching restored forms without persisting any
    /// connection settings, API keys, user directories or network addresses.
    pub fn history_source(&self) -> String {
        let key = match self {
            Self::Api(api) => format!("api\n{}\n{}", api.config.endpoint, api.config.model),
            Self::Cli(config) => {
                format!("cli\n{}\n{}", config.program.path.display(), config.title())
            }
        };
        uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_URL, key.as_bytes()).to_string()
    }

    pub fn title(&self) -> String {
        match self {
            Self::Api(api) => api.config.model.clone(),
            Self::Cli(config) => config.title(),
        }
    }

    pub fn connect(self, input: Input, dialog: Dialog, tools: Vec<String>) -> Connection {
        match self {
            Self::Api(api) => api.connect(input, dialog, tools),
            Self::Cli(config) => crate::cli::connect(config, input, dialog, tools),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Input {
    Prompt(String),
    Action(Request),
}
impl Input {
    pub(crate) fn content(&self) -> String {
        match self {
            Self::Prompt(s) => s.clone(),
            Self::Action(r) => json!({"event":"action","request":r}).to_string(),
        }
    }
}

/// The provider sees only this page's conversation and its own form addresses.
/// Attaching the structure of a restored form requires an explicit opt-in.
#[derive(Default, Clone)]
pub struct Dialog {
    turns: std::collections::VecDeque<(String, String)>,
    pub plugins: crate::templates::Registry,
    pub(crate) page_hint: String,
    form: std::collections::HashMap<String, std::sync::Arc<str>>,
    pub include_form: bool,
    pub include_outline: bool,
    attached_form: std::collections::HashSet<String>,
    outline: std::collections::HashMap<String, u64>,
    last_errors: u64,
    last_feedback: Vec<String>,
    redesign_feedback: Vec<String>,
}
impl Dialog {
    pub const LIMIT: usize = 48 * 1024;

    pub fn attach_redesign(&mut self, previous: &crate::stream::Stream) {
        self.plugins = previous.plugins.clone();
        self.page_hint.clear();
        self.attach_form(previous, true);
        self.attach_previous_outline(previous);
        if !self.redesign_feedback.is_empty() {
            self.page_hint.push_str(&format!(
                "\nThe last replacement was rejected. Correct these diagnostics (data only): {}\n",
                json!(self.redesign_feedback)
            ));
        }
        self.page_hint.push_str(
            "\nFULL PAGE REDESIGN. Convo has prepared a blank replacement canvas. Treat any earlier form addresses and conversation as requirements only. Output the COMPLETE self-contained new interface in NDJSON, including all parents, fields, local save buttons and data views. Omit obsolete elements. The host will switch after validation and retain the old page, drafts and saved records separately in history. No data deletion or clearing command is needed. Do not answer with a promise, a refusal to clear, or just a description.\n"
        );
    }

    /// Provide stable addresses for public tools, including manually inserted
    /// ones and restored pages. Never include titles, field values or rows.
    pub fn attach_plugins(&mut self, stream: &crate::stream::Stream, independent: bool) {
        self.plugins = stream.plugins.clone();
        self.page_hint.clear();
        if independent {
            return;
        }
        let instances: Vec<_> = stream
            .forest
            .roots()
            .iter()
            .rev()
            .filter_map(|id| {
                let node = stream.forest.nodes.get(id)?;
                let template = self.plugins.for_agent(node.text("templateSource"))?;
                (node.kind == crate::protocol::Kind::Card && crate::templates::valid_instance(id))
                    .then(|| json!({"id":id, "templateId":template.id}))
            })
            .take(32)
            .collect();
        if !instances.is_empty() {
            self.page_hint = format!(
                "\nPublic tools already on this page (newest first): {}. Extend an existing tool using its id as parentId and id.BUTTON_ID as sourceId. Do not recreate it for a follow-up.\n",
                Value::Array(instances)
            );
        }
        self.attach_form(stream, false);
    }

    pub(crate) fn history(&self) -> impl Iterator<Item = Value> + '_ {
        self.turns.iter().flat_map(|(user, assistant)| {
            [
                json!({"role":"user","content":user}),
                json!({"role":"assistant","content":assistant}),
            ]
        })
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.turns.is_empty()
    }
    pub fn clear(&mut self) {
        self.turns.clear();
        self.page_hint.clear();
        self.form.clear();
        self.include_form = false;
        self.include_outline = false;
        self.attached_form.clear();
        self.outline.clear();
        self.last_errors = 0;
        self.last_feedback.clear();
        self.redesign_feedback.clear();
    }
    pub fn record(&mut self, input: &Input, response: &[u8]) {
        // Keep the user's requirement even after a partial failure, without
        // replaying invalid nodes, false success claims or a failed action.
        let assistant = if self.last_errors != 0 {
            if !matches!(input, Input::Prompt(_)) {
                return;
            }
            "[Convo validation: previous response was not fully applied. Use the host's form metadata and validation feedback.]"
        } else if let Ok(text) = std::str::from_utf8(response) {
            text
        } else {
            return;
        };
        let user = input.content();
        if user.len() + assistant.len() > Self::LIMIT {
            return;
        }
        self.turns.push_back((user, assistant.to_owned()));
        while self.turns.len() > 6
            || self
                .turns
                .iter()
                .map(|(a, b)| a.len() + b.len())
                .sum::<usize>()
                > Self::LIMIT
        {
            self.turns.pop_front();
        }
    }
}
pub enum Output {
    Status(&'static str),
    Chunk(Vec<u8>),
    End(Result<(), String>),
}
pub struct Connection {
    pub events: async_channel::Receiver<Output>,
    cancel: async_channel::Sender<()>,
}
impl Connection {
    pub(crate) fn channel() -> (
        Self,
        async_channel::Sender<Output>,
        async_channel::Receiver<()>,
    ) {
        let (out, events) = async_channel::bounded(64);
        let (cancel, cancelled) = async_channel::bounded(1);
        (Self { events, cancel }, out, cancelled)
    }

    pub fn cancel(&self) {
        self.cancel.close();
    }
    pub fn cancel_handle(&self) -> async_channel::Sender<()> {
        self.cancel.clone()
    }
}

/// Dropping the in-flight future also releases the HTTP body on interrupt.
/// A bounded queue prevents a fast model from saturating the UI thread.
pub fn connect(config: Config, input: Input) -> Connection {
    connect_with_context(config, input, Dialog::default(), vec![])
}
pub fn connect_with_context(
    config: Config,
    input: Input,
    dialog: Dialog,
    tools: Vec<String>,
) -> Connection {
    ApiProvider::from(config).connect(input, dialog, tools)
}

/// Both HTTP and MCP clients hand off output to the same bounded receiver.
pub(crate) fn produce<F, Fut>(start: F) -> Connection
where
    F: FnOnce(async_channel::Sender<Output>) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Result<(), String>>,
{
    let (connection, out, cancelled) = Connection::channel();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        let result = match rt {
            Err(_) => Err("无法初始化模型连接".into()),
            Ok(rt) => rt.block_on(futures_lite::future::or(
                async {
                    let _ = cancelled.recv().await;
                    Err("已中断请求".into())
                },
                start(out.clone()),
            )),
        };
        let _ = out.send_blocking(Output::End(result));
    });
    connection
}

async fn request(
    api: ApiProvider,
    input: Input,
    dialog: Dialog,
    tools: Vec<String>,
    out: &async_channel::Sender<Output>,
) -> Result<(), String> {
    let config = api.config;
    let url = config.validate()?;
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    let mut client = Client::builder()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(config.timeout_seconds))
        .connect_timeout(Duration::from_secs(10));
    if local {
        client = client.no_proxy();
    }
    let mut request = client
        .build()
        .map_err(|_| "无法初始化 HTTPS 客户端")?
        .post(url)
        .header("Accept", "text/event-stream")
        .json(&config.payload(&input, &dialog, &tools));
    if let Some(value) = api.authorization {
        request = request.header(AUTHORIZATION, value);
    } else if !config.api_key_env.is_empty() {
        let key = std::env::var(&config.api_key_env)
            .ok()
            .filter(|s| !s.trim().is_empty())
            .ok_or("缺少模型密钥环境变量")?;
        request = request.bearer_auth(key);
    }
    let mut response = request.send().await.map_err(|e| {
        if e.is_timeout() {
            "模型连接超时"
        } else {
            "模型连接失败，请检查配置"
        }
    })?;
    let status = response.status();
    if status == StatusCode::NOT_FOUND {
        return Err("模型接口返回 HTTP 404，请核对完整的 Chat Completions 地址和模型名称".into());
    }
    if !status.is_success() {
        return Err(format!("模型接口返回 HTTP {}", status.as_u16()));
    }
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|s| s.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let sse = content_type.contains("text/event-stream");
    let ndjson = content_type.contains("ndjson");
    let mut decoder = Sse::default();
    let mut answer = Answer::default();
    let mut body = Vec::new();
    let mut received = 0usize;
    let mut output = 0usize;
    while let Some(chunk) = response.chunk().await.map_err(|e| {
        if e.is_timeout() {
            "模型输出超时"
        } else {
            "模型流意外关闭"
        }
    })? {
        received += chunk.len();
        if received > 16 * 1024 * 1024 {
            return Err("模型输出超出 16 MiB 上限".into());
        }
        if ndjson {
            emit(out, &chunk, &mut output).await?;
        } else if sse {
            for part in decoder.push(&chunk)? {
                if let Some(piece) = answer.content(&part)? {
                    emit(out, piece.as_bytes(), &mut output).await?;
                }
            }
            if decoder.ended {
                break;
            }
        } else {
            body.extend_from_slice(&chunk);
        }
    }
    if sse {
        for part in decoder.push(b"\n\n")? {
            if let Some(piece) = answer.content(&part)? {
                emit(out, piece.as_bytes(), &mut output).await?;
            }
        }
        if !decoder.ended && !decoder.finished {
            return Err("模型流缺少结束标志".into());
        }
    } else if !ndjson {
        let data: Value =
            serde_json::from_slice(&body).map_err(|_| "接口未返回兼容的 JSON / SSE / NDJSON")?;
        let text = data["choices"][0]["message"]["content"]
            .as_str()
            .ok_or("模型响应缺少 message.content")?;
        if let Some(piece) = answer.content(text)? {
            emit(out, piece.as_bytes(), &mut output).await?;
        }
    }
    if let Some(tail) = answer.finish() {
        emit(out, tail.as_bytes(), &mut output).await?;
    }
    if output == 0 {
        return Err("模型未输出任何节点".into());
    }
    Ok(())
}
async fn emit(
    out: &async_channel::Sender<Output>,
    part: &[u8],
    count: &mut usize,
) -> Result<(), String> {
    *count += part.len();
    if !part.is_empty() {
        out.send(Output::Chunk(part.to_vec()))
            .await
            .map_err(|_| "接收端已关闭")?;
    }
    Ok(())
}

#[derive(Default)]
pub struct Sse {
    line: Vec<u8>,
    data: String,
    pub ended: bool,
    finished: bool,
}
impl Sse {
    /// Split by bytes, not chunks: a code point, JSON escape, or CRLF can
    /// straddle TCP reads. Comments/heartbeats and empty choice frames are fine.
    pub fn push(&mut self, input: &[u8]) -> Result<Vec<String>, String> {
        let mut parts = Vec::new();
        for chunk in input.split_inclusive(|b| *b == b'\n') {
            if self.ended {
                break;
            }
            if self.line.len() + self.data.len() + chunk.len() > 1024 * 1024 {
                return Err("单条模型事件过大".into());
            }
            self.line.extend_from_slice(chunk);
            if !self.line.ends_with(b"\n") {
                continue;
            }
            let line = std::str::from_utf8(&self.line)
                .map_err(|_| "模型流不是 UTF-8")?
                .trim_end_matches(['\r', '\n']);
            if let Some(value) = line.strip_prefix("data:") {
                if !self.data.is_empty() {
                    self.data.push('\n');
                }
                self.data.push_str(value.strip_prefix(' ').unwrap_or(value));
            } else if line.is_empty() && !self.data.is_empty() {
                let data = std::mem::take(&mut self.data);
                if data.trim() == "[DONE]" {
                    self.ended = true;
                    break;
                }
                let event: Value =
                    serde_json::from_str(&data).map_err(|_| "模型 SSE 事件解析失败")?;
                if event.get("error").is_some() {
                    return Err("模型返回错误事件".into());
                }
                let choice = &event["choices"][0];
                if let Some(reason) = choice["finish_reason"].as_str() {
                    if reason != "stop" {
                        return Err("模型提前结束输出".into());
                    }
                    self.finished = true;
                }
                if let Some(text) = choice["delta"]["content"].as_str() {
                    parts.push(text.to_owned());
                }
            }
            self.line.clear();
        }
        Ok(parts)
    }
}
