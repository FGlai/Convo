//! UI-independent session state. Mock playback and live agent streams both own
//! a single input buffer. A stream id is a lease, revoked on cancel or replace.
use crate::{
    actions::{self, Request, Response},
    catalog::SCENES,
    protocol::{Kind, Model, Node},
    stream::{Origin, Stream},
};
use serde_json::{Value, json};
use std::{collections::VecDeque, time::Duration};

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speed {
    Slow,
    #[default]
    Normal,
    Fast,
    Instant,
}
impl Speed {
    pub fn label(self) -> &'static str {
        match self {
            Self::Slow => "0.25×",
            Self::Normal => "1×",
            Self::Fast => "3×",
            Self::Instant => "即时",
        }
    }
    fn factor(self) -> f64 {
        match self {
            Self::Slow => 0.25,
            Self::Normal => 1.,
            Self::Fast => 3.,
            Self::Instant => f64::INFINITY,
        }
    }
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    #[default]
    Ready,
    Streaming,
    Waiting,
    Paused,
    Done,
    Stopped,
    Failed,
}
impl State {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ready => "就绪",
            Self::Streaming => "生成中",
            Self::Waiting => "等待响应",
            Self::Paused => "已暂停",
            Self::Done => "已完成",
            Self::Stopped => "已中断",
            Self::Failed => "操作失败",
        }
    }
}
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    #[default]
    Demo,
    Mcp,
    Model,
}
#[derive(Debug, Clone)]
pub struct Notice {
    pub text: String,
    pub ok: bool,
}

struct Playback {
    bytes: Vec<u8>,
    pos: usize,
    origin: Origin,
    wait: f64,
    carry: f64,
    rate: f64,
    reply: Option<Response>,
}

/// One active producer. A numbered stream retains only the latest fragment
/// so a retry after a lost acknowledgement never repeats a local mutation.
struct Lease {
    id: u64,
    ordered: Option<Ordered>,
}

#[derive(Default)]
struct Ordered {
    last: u64,
    bytes: Vec<u8>,
}

pub const EVENT_LIMIT: usize = 64;

#[derive(Default)]
pub struct Engine {
    pub stream: Stream,
    pub state: State,
    pub speed: Speed,
    pub owner: Owner,
    /// A trusted host, never streamed input, grants tool access.
    pub allowed_tools: Vec<String>,
    pub scene: Option<usize>,
    pub title: String,
    pub confirmation: Option<Request>,
    pub busy: Option<Request>,
    pub last_request: Option<Request>,
    pub notice: Option<Notice>,
    /// A transport failure stays visible after the transient notification.
    pub response_error: Option<String>,
    pub elapsed: Duration,
    pub first_node: Option<Duration>,
    pub epoch: u64,
    pub revision: u64,
    pub sample: u64,
    next_request: u64,
    playback: Option<Playback>,
    external: Option<Lease>,
    // A full redesign is decoded against an empty page. The current page,
    // its bindings and SQLite identity stay live until validation succeeds.
    replacement: Option<Box<Stream>>,
    pending_prompt: Option<u64>,
    generation_errors: u64,
    generation_lines: u64,
    seq: u64,
    pub events: VecDeque<Value>,
}

// Two invalid lines and an unknown type are followed by a real node. This is
// also useful while testing the editor and the agent connector.
pub const FAULTS: &str = concat!(
    "{\"id\":\"bad\",\"type\":\n",
    "{\"id\":\"bad-schema\",\"parentId\":null,\"type\":\"progress\",\"props\":{\"value\":\"many\"}}\n",
    "{\"id\":\"unknown\",\"parentId\":null,\"type\":\"html\",\"props\":{}}\n",
    "{\"id\":\"recovered\",\"parentId\":null,\"type\":\"alert\",\"props\":{\"tone\":\"success\",\"message\":\"已隔离 3 条错误，后续节点正常渲染。\"}}\n"
);

impl Engine {
    pub fn demo(index: usize, speed: Speed) -> Self {
        let mut engine = Engine {
            speed,
            ..Default::default()
        };
        engine.play_scene(index);
        engine
    }

    pub fn can_stop(&self) -> bool {
        self.playback.is_some()
            || self.external.is_some()
            || self.busy.is_some()
            || self.pending_prompt.is_some()
    }
    pub fn ticking(&self) -> bool {
        self.playback.is_some() && self.state != State::Paused
    }
    pub fn pausable(&self) -> bool {
        self.playback.is_some()
    }
    pub fn external_id(&self) -> Option<u64> {
        self.external.as_ref().map(|lease| lease.id)
    }
    /// Progress and diagnostics describe the pending design, never the old
    /// form. Rendering and local data access continue to use self.stream.
    pub fn response_stream(&self) -> &Stream {
        self.replacement.as_deref().unwrap_or(&self.stream)
    }

    pub fn has_replacement(&self) -> bool {
        self.replacement.is_some()
    }
    pub fn pending_prompt(&self) -> Option<u64> {
        self.pending_prompt
    }
    pub fn saving_locally(&self) -> bool {
        self.busy
            .as_ref()
            .is_some_and(|r| r.action_id == actions::SAVE_LOCAL_FORM)
    }
    pub fn pause_or_resume(&mut self) {
        if self.pausable() {
            self.state = if self.state == State::Paused {
                State::Streaming
            } else {
                State::Paused
            };
        }
    }
    pub fn report(&mut self, text: impl Into<String>, ok: bool) {
        self.notice = Some(Notice {
            text: text.into(),
            ok,
        });
    }

    fn event(&mut self, mut value: Value) {
        if self.owner != Owner::Mcp {
            return;
        }
        self.seq += 1;
        value["seq"] = json!(self.seq);
        value["epoch"] = json!(self.epoch);
        value["revision"] = json!(self.revision);
        self.events.push_back(value);
        while self.events.len() > EVENT_LIMIT {
            self.events.pop_front();
        }
    }
    pub fn events_after(&self, after: u64) -> Value {
        let events: Vec<_> = self
            .events
            .iter()
            .filter(|e| e["seq"].as_u64().unwrap_or_default() > after)
            .collect();
        let oldest = self.events.front().and_then(|e| e["seq"].as_u64());
        let missed = oldest.map_or(0, |n| n.saturating_sub(after.saturating_add(1)));
        json!({"cursor":self.seq,"events":events,"oldest":oldest,"missed":missed,"reset":after > self.seq})
    }
    pub fn request_prompt(&mut self, prompt: &str) -> Result<(), String> {
        if (self.can_stop() && self.pending_prompt.is_none()) || self.confirmation.is_some() {
            return Err("请先中断当前操作".into());
        }
        if prompt.trim().is_empty() {
            return Err("请输入指令".into());
        }
        if self.owner != Owner::Mcp {
            return Err("未连接 MCP 客户端".into());
        }
        self.stream.begin_turn();
        self.response_error = None;
        self.event(json!({"event":"prompt","text":prompt}));
        self.pending_prompt = Some(self.seq);
        self.state = State::Waiting;
        self.report("已将指令交给 Agent", true);
        Ok(())
    }

    pub fn interrupt(&mut self) {
        self.confirmation = None;
        if !self.can_stop() || self.saving_locally() {
            return;
        }
        let prompt = self.pending_prompt.take();
        self.event(json!({"event":"cancel","streamId":self.external_id(),"requestId":self.busy.as_ref().map(|r|r.request_id),"promptSeq":prompt}));
        self.playback = None;
        self.external = None;
        self.busy = None;
        let stream = self.replacement.as_deref_mut().unwrap_or(&mut self.stream);
        stream.cancel_edits();
        stream.discard_partial();
        stream.finish(Origin::Agent);
        self.epoch += 1;
        self.state = State::Stopped;
    }

    fn reset(&mut self) {
        self.interrupt();
        self.replacement = None;
        let plugins = self.stream.plugins.clone();
        self.stream = Stream::default();
        self.stream.plugins = plugins;
        self.last_request = None;
        self.confirmation = None;
        self.busy = None;
        self.pending_prompt = None;
        self.notice = None;
        self.response_error = None;
        self.scene = None;
        self.sample = 0;
        self.revision += 1;
    }
    fn start(&mut self) {
        self.replacement = None;
        self.stream.begin_turn();
        self.stream.take_append_transcript();
        self.response_error = None;
        self.elapsed = Duration::ZERO;
        self.first_node = None;
        self.generation_errors = self.stream.trace.errors;
        self.generation_lines = self.stream.trace.received;
        self.epoch += 1;
        self.state = State::Streaming;
    }
    pub fn play_scene(&mut self, index: usize) {
        let Some(scene) = SCENES.get(index) else {
            return;
        };
        self.reset();
        self.scene = Some(index);
        self.title = scene.label.clone();
        self.owner = Owner::Demo;
        self.stream.model = Model(scene.initial.clone());
        self.play(scene.ndjson().to_owned(), Origin::Scene, None);
    }
    pub fn play_custom(&mut self, title: String, text: String) {
        self.reset();
        self.owner = Owner::Demo;
        self.title = title;
        self.play(text, Origin::Scene, None);
    }

    /// Install a validated, fully hydrated tree. No action, playback or old
    /// stream lease may survive a history switch.
    pub fn restore_snapshot(
        &mut self,
        title: String,
        stream: Stream,
        owner: Owner,
        scene: Option<&str>,
    ) {
        self.reset();
        self.start();
        self.owner = owner;
        self.title = title;
        self.scene = scene.and_then(|id| SCENES.iter().position(|s| s.id == id));
        let plugins = self.stream.plugins.clone();
        self.stream = stream;
        self.stream.plugins = plugins;
        self.state = State::Done;
    }
    pub fn clear_for_model(&mut self, title: &str) {
        self.clear_page(Owner::Model, title);
    }
    /// The host checked that the tool can be continued with this provider.
    /// Drop transport-specific state while keeping the page and its revision.
    pub fn reconnect(&mut self, owner: Owner, title: String) {
        if self.saving_locally() {
            return;
        }
        self.interrupt();
        self.start();
        self.owner = owner;
        self.title = title;
        self.last_request = None;
        self.state = State::Done;
    }
    pub fn clear_local(&mut self) {
        self.clear_page(Owner::Demo, "本机工具");
    }
    pub fn exchange_page(&mut self, inactive: &mut Self) {
        assert!(!self.can_stop() && !inactive.can_stop());
        inactive.epoch = self.epoch + 1;
        inactive.revision = self.revision + 1;
        inactive.next_request = self.next_request;
        inactive.seq = self.seq;
        inactive.speed = self.speed;
        std::mem::swap(&mut self.allowed_tools, &mut inactive.allowed_tools);
        std::mem::swap(&mut self.stream.plugins, &mut inactive.stream.plugins);
        std::mem::swap(self, inactive);
    }
    fn clear_page(&mut self, owner: Owner, title: &str) {
        self.reset();
        self.epoch += 1;
        self.title = title.to_string();
        self.owner = owner;
        self.state = State::Ready;
        self.elapsed = Duration::ZERO;
        self.first_node = None;
    }

    fn feed(&mut self, bytes: &[u8], origin: Origin) {
        let stream = self.replacement.as_deref_mut().unwrap_or(&mut self.stream);
        let previous = stream.trace.received;
        stream.push(bytes, origin);
        if self.first_node.is_none() && stream.trace.received > previous {
            self.first_node = Some(self.elapsed)
        }
    }

    fn play(&mut self, text: String, origin: Origin, reply: Option<Response>) {
        self.start();
        if text.is_empty() {
            self.state = State::Ready;
            return;
        }
        let bytes = text.into_bytes();
        let action = reply.is_some();
        let mut pos = 0;
        if !action {
            // First paint has real content, including the first part of the next line.
            pos = bytes
                .iter()
                .position(|&b| b == b'\n')
                .map(|end| (end + 19).min(bytes.len()))
                .unwrap_or(bytes.len());
            self.feed(&bytes[..pos], origin);
        }
        let rate = (bytes.len() as f64 / if action { 0.46 } else { 1.05 }).clamp(600., 16000.);
        self.playback = Some(Playback {
            bytes,
            pos,
            origin,
            wait: if action { 0.38 } else { 0. },
            carry: 0.,
            rate,
            reply,
        });
        self.advance(Duration::ZERO);
    }

    /// Called at display cadence. The mock is paced by the elapsed clock, not
    /// by an artificial delay for every character, line or component.
    pub fn advance(&mut self, dt: Duration) {
        if self.state == State::Paused {
            return;
        }
        if self.external.is_some() {
            self.elapsed += dt;
            return;
        }
        let Some(mut job) = self.playback.take() else {
            return;
        };
        self.elapsed += dt;
        let mut seconds = dt.as_secs_f64();
        if job.wait > 0. {
            let used = job.wait.min(seconds);
            job.wait -= used;
            seconds -= used;
            if job.wait > 0. {
                self.state = State::Waiting;
                self.playback = Some(job);
                return;
            }
            self.state = State::Streaming;
        }
        let amount = if self.speed == Speed::Instant {
            job.bytes.len()
        } else {
            job.carry += seconds * job.rate * self.speed.factor();
            let n = job.carry.floor() as usize;
            job.carry -= n as f64;
            n
        };
        let end = job.pos.saturating_add(amount).min(job.bytes.len());
        self.feed(&job.bytes[job.pos..end], job.origin);
        job.pos = end;
        if job.pos < job.bytes.len() {
            self.playback = Some(job);
            return;
        }
        self.stream.finish(job.origin);
        self.state = State::Done;
        if let Some(reply) = job.reply {
            let ok = reply.ok && self.generation_errors == self.stream.trace.errors;
            if ok {
                for (key, value) in reply.changes {
                    // Preserve edits made while the mock request was in flight.
                    let payload_key = match key.as_str() {
                        "/newTask" => "text",
                        "/tasks" => "tasks",
                        _ => "",
                    };
                    if self.busy.as_ref().and_then(|r| r.payload.get(payload_key))
                        == Some(self.stream.model.get(&key))
                    {
                        self.stream.model.set(&key, value);
                    }
                }
            } else {
                self.state = State::Failed;
            }
            let message = if reply.ok && !ok {
                "动作响应含有无效节点".into()
            } else {
                reply.message
            };
            self.report(message, ok);
            self.busy = None;
        }
    }

    pub fn action(&mut self, id: &str) -> Result<(), String> {
        if self.busy.is_some() || self.confirmation.is_some() {
            return Err("请勿重复提交".into());
        }
        let node = self.stream.forest.nodes.get(id).ok_or("节点不存在")?;
        if !self.stream.forest.attached(id) {
            return Err("请等待组件挂载到页面".into());
        }
        self.stream.forest.check_action(node)?;
        let mut request = Request::resolve(self.next_request + 1, node, &self.stream.model)
            .ok_or("该节点没有可执行的动作")?;
        if self.owner != Owner::Mcp && request.action_id == "stats_weather" {
            request.confirm = "向 Open-Meteo 查询该城市的天气统计？".into();
        } else if request.action_id == actions::SAVE_LOCAL_FORM {
            request.validate_local_form(node, &self.stream.forest)?;
            request.confirm = "将以下表单数据保存到本机？".into();
        } else if self.owner != Owner::Mcp
            && let Some(tool) = request.action_id.strip_prefix("mcp:")
        {
            if !self.allowed_tools.iter().any(|name| name == tool) {
                return Err("该 MCP 工具未配置或不在白名单中".into());
            }
            request.confirm = format!("调用 MCP 工具 {tool}？");
        } else if self.owner != Owner::Demo
            && !request.payload.is_empty()
            && request.confirm.is_empty()
        {
            request.confirm = "确认发送以下数据？".into();
        }
        if self.can_stop() {
            self.interrupt();
        }
        self.next_request += 1;
        if request.confirm.is_empty() {
            self.submit(request);
        } else {
            self.confirmation = Some(request);
        }
        Ok(())
    }
    pub fn confirm(&mut self) {
        if let Some(req) = self.confirmation.take() {
            self.submit(req)
        }
    }
    pub fn dismiss(&mut self) {
        self.confirmation = None;
    }

    fn submit(&mut self, request: Request) {
        self.pending_prompt = None;
        self.replacement = None;
        self.stream.begin_turn();
        self.response_error = None;
        self.last_request = Some(request.clone());
        self.busy = Some(request.clone());
        self.notice = None;
        if request.action_id == actions::SAVE_LOCAL_FORM {
            self.state = State::Waiting;
            return;
        }
        if self.owner == Owner::Demo
            && request.action_id != "stats_weather"
            && !request.action_id.starts_with("mcp:")
        {
            let mut reply = if request.action_id == "sample" {
                self.sample += 1;
                actions::sample(&self.stream.forest, self.sample)
            } else {
                actions::mock(&request, &self.stream.forest)
            };
            let lines = std::mem::take(&mut reply.lines);
            self.play(lines, Origin::Action, Some(reply));
        } else {
            self.state = State::Waiting;
            self.event(json!({"event":"action","request":request}));
        }
    }

    pub fn finish_local_form(&mut self, request_id: u64, saved: bool) -> bool {
        if self.busy.as_ref().is_none_or(|req| {
            req.request_id != request_id || req.action_id != actions::SAVE_LOCAL_FORM
        }) {
            return false;
        }
        self.busy = None;
        self.state = if saved { State::Done } else { State::Failed };
        self.response_error = None;
        true
    }

    /// This example is a local producer. It holds the same cancellable stream
    /// lease as an agent and can only refresh the embedded monitoring scene.
    pub fn can_monitor(&self) -> bool {
        self.owner == Owner::Demo
            && self
                .scene
                .and_then(|i| SCENES.get(i))
                .is_some_and(|s| s.id == "monitor")
            && self.playback.is_none()
            && self.busy.is_none()
            && self.stream.forest.nodes.contains_key("samples")
    }

    pub fn start_monitor(&mut self) -> Result<u64, String> {
        if !self.can_monitor() {
            return Err("请等待监控图表加载完成".into());
        }
        self.begin_external(Owner::Demo, "", false, None)
    }

    pub fn next_sample(&mut self, id: u64) -> Result<String, String> {
        if !self.can_monitor() || self.external_id() != Some(id) {
            return Err("采样已经停止".into());
        }
        self.sample += 1;
        Ok(actions::sample(&self.stream.forest, self.sample).lines)
    }

    pub fn begin_external(
        &mut self,
        owner: Owner,
        title: &str,
        replace: bool,
        request_id: Option<u64>,
    ) -> Result<u64, String> {
        self.begin_stream(owner, title, replace, request_id, false)
    }

    /// Only an explicit user request may trigger this. Model nodes have no
    /// ability to erase a page or delete previously submitted records.
    pub fn begin_redesign(&mut self) -> Result<u64, String> {
        if self.owner != Owner::Model {
            return Err("请先连接原模型".into());
        }
        let id = self.begin_external(Owner::Model, "", false, None)?;
        let mut next = Box::<Stream>::default();
        next.plugins = self.stream.plugins.clone();
        self.replacement = Some(next);
        self.generation_errors = 0;
        self.generation_lines = 0;
        Ok(id)
    }

    pub fn enable_page_edits(&mut self, scope: crate::stream::EditScope) {
        if self.owner == Owner::Model
            && self.external.is_some()
            && self.busy.is_none()
            && self.replacement.is_none()
            && !self.stream.appending()
        {
            self.stream.enable_edits(scope);
        }
    }

    fn finish_redesign(&mut self, mut next: Box<Stream>, ok: bool, message: &str) {
        self.external = None;
        let problem = if ok {
            next.finish(Origin::Agent);
            let errors = next.unresolved(0);
            if errors > 0 {
                let reason = next
                    .forest
                    .iter()
                    .find(|node| node.id.starts_with('~'))
                    .map(|node| node.text("message"))
                    .unwrap_or("请检查父节点与组件定义");
                Some(format!("新页面有 {errors} 处节点校验错误 · {reason}"))
            } else if let Some(issue) = next.forest.issues().first() {
                Some(format!("{} · {}", issue.node_id, issue.message))
            } else if next.forest.iter().any(|n| n.kind == Kind::Error)
                || !next.forest.iter().any(|n| {
                    matches!(
                        n.kind,
                        Kind::Field
                            | Kind::Toggle
                            | Kind::List
                            | Kind::Button
                            | Kind::Metric
                            | Kind::Chart
                            | Kind::Table
                            | Kind::Progress
                            | Kind::Timeline
                            | Kind::Kv
                    )
                })
            {
                Some("未收到完整的新报表或工具".to_owned())
            } else {
                None
            }
        } else {
            next.finish_failed(Origin::Agent);
            Some(if message.is_empty() {
                "生成中断".to_owned()
            } else {
                message.to_owned()
            })
        };
        if let Some(problem) = problem {
            let warning = format!("{problem}，原页面和数据已保留");
            self.replacement = Some(next);
            self.state = State::Failed;
            self.response_error = Some(warning.clone());
            self.report(warning, false);
            return;
        }
        if self.first_node.is_none() {
            self.first_node = Some(self.elapsed);
        }
        self.stream = *next;
        self.revision += 1;
        self.scene = None;
        self.last_request = None;
        self.state = State::Done;
        self.report("已切换到新设计，旧版和原记录可从历史打开", true);
    }

    pub fn begin_stream(
        &mut self,
        owner: Owner,
        title: &str,
        replace: bool,
        request_id: Option<u64>,
        ordered: bool,
    ) -> Result<u64, String> {
        if self.saving_locally() {
            return Err("本机保存正在进行，不能由外部响应完成".into());
        }
        if self.external.is_some() || self.playback.is_some() || self.confirmation.is_some() {
            return Err("已有操作正在进行，请先完成或取消".into());
        }
        if self.busy.as_ref().map(|r| r.request_id) != request_id {
            return Err("requestId 不匹配或动作已被取消".into());
        }
        if replace && request_id.is_some() {
            return Err("动作响应请使用 append 模式".into());
        }
        // Claim a prompt only after all checks pass. Resetting its canvas
        // should not emit a cancellation for the response we just accepted.
        self.pending_prompt = None;
        if replace {
            self.reset();
        }
        if !title.trim().is_empty() {
            self.title = title.chars().take(80).collect();
        }
        self.owner = owner;
        self.start();
        self.external = Some(Lease {
            id: self.epoch,
            ordered: ordered.then(Ordered::default),
        });
        Ok(self.epoch)
    }

    pub fn external_chunk(&mut self, id: u64, chunk: &[u8]) -> Result<(), String> {
        self.push_fragment(id, None, chunk)
    }

    pub fn push_fragment(&mut self, id: u64, seq: Option<u64>, chunk: &[u8]) -> Result<(), String> {
        let Some(lease) = self.external.as_mut().filter(|lease| lease.id == id) else {
            return Err("流已结束或被中断".into());
        };
        match (&mut lease.ordered, seq) {
            (Some(order), Some(seq)) => {
                if seq != 0 && seq == order.last && chunk == order.bytes {
                    return Ok(());
                }
                if seq != order.last + 1 {
                    return Err(format!("分片序号不匹配，期望 seq={}", order.last + 1));
                }
                order.last = seq;
                order.bytes.clear();
                order.bytes.extend_from_slice(chunk);
            }
            (Some(_), None) => return Err("有序流需要 seq".into()),
            (None, Some(_)) => return Err("请在 ui_begin 时启用 ordered".into()),
            (None, None) => {}
        }
        self.feed(
            chunk,
            if self.busy.is_some() {
                Origin::Action
            } else {
                Origin::Agent
            },
        );
        Ok(())
    }

    pub fn end_external(&mut self, id: u64, ok: bool, message: &str) -> Result<(), String> {
        self.end_stream(id, None, ok, message)
    }

    /// Excludes earlier turns and local insertions interleaved with this stream.
    pub fn turn_errors(&self) -> u64 {
        let stream = self.response_stream();
        if self.owner == Owner::Model {
            stream.unresolved(self.generation_errors) + stream.turn_issues.len() as u64
        } else {
            stream.trace.errors.saturating_sub(self.generation_errors)
        }
    }

    pub fn end_stream(
        &mut self,
        id: u64,
        last_seq: Option<u64>,
        ok: bool,
        message: &str,
    ) -> Result<(), String> {
        let Some(lease) = self.external.as_ref().filter(|lease| lease.id == id) else {
            return Err("过期的 streamId".into());
        };
        if lease.ordered.as_ref().map(|order| order.last) != last_seq {
            return Err("lastSeq 与已接收的分片不匹配，请核对 nextSeq".into());
        }
        if let Some(next) = self.replacement.take() {
            self.finish_redesign(next, ok, message);
            return Ok(());
        }
        let action = self.busy.take().is_some();
        let origin = if action {
            Origin::Action
        } else {
            Origin::Agent
        };
        if ok {
            self.stream.finish(origin);
        } else {
            self.stream.finish_failed(origin);
        }
        let received = self.stream.trace.received - self.generation_lines;
        let errors = self.turn_errors();
        if received > 0 && self.first_node.is_none() {
            self.first_node = Some(self.elapsed);
        }
        let rejected = self.stream.unresolved(self.generation_errors);
        let invalid_response = ok
            && ((self.owner == Owner::Model && (received == 0 || rejected >= received))
                || (action && errors > 0));
        let message = if invalid_response {
            "响应未通过节点校验，请检查模型输出"
        } else {
            message
        };
        let ok = ok && !invalid_response;
        self.external = None;
        self.state = if ok { State::Done } else { State::Failed };
        if let Some(reason) = self.stream.edit_failure() {
            let warning = format!("{reason}。原组件已保留，可继续修复");
            self.state = State::Done;
            self.response_error = Some(warning.clone());
            self.report(warning, false);
            return Ok(());
        }
        if ok && errors > 0 && self.owner == Owner::Model {
            let warning = if let Some(issue) = self.stream.turn_issues.first() {
                format!(
                    "本轮有 {errors} 处节点校验错误，{} · {}。可继续要求修复",
                    issue.node_id, issue.message
                )
            } else {
                format!("本轮有 {errors} 处节点校验错误，已保留通过校验的内容。可继续要求修复")
            };
            self.response_error = Some(warning.clone());
            self.report(warning, false);
            return Ok(());
        }
        if ok
            && self.owner == Owner::Model
            && !action
            && let Some(summary) = self.stream.edit_summary()
        {
            self.report(summary, true);
        } else if ok
            && self.owner == Owner::Model
            && message.is_empty()
            && !action
            && self.stream.trace.errors > self.generation_errors
        {
            self.report("本轮的节点错误已修正，已应用最终版本", true);
        } else if !message.is_empty() || action || !ok {
            let msg = if message.is_empty() {
                if ok { "操作完成" } else { "响应失败" }
            } else {
                message
            };
            if !ok {
                self.response_error = Some(msg.to_owned());
            }
            self.report(msg, ok);
        }
        Ok(())
    }

    pub fn add_node(&mut self, mut node: Node) -> Result<String, String> {
        if node.id.is_empty() {
            let mut i = self.stream.forest.nodes.len() + 1;
            loop {
                node.id = format!("custom-{i}");
                if !self.stream.forest.nodes.contains_key(&node.id) {
                    break;
                }
                i += 1;
            }
        }
        node.validate()?;
        if node
            .parent_id
            .as_ref()
            .is_some_and(|id| !self.stream.forest.nodes.contains_key(id))
        {
            return Err("所选父节点已不存在".into());
        }
        self.stream.can_attach(&node)?;
        let mut text = serde_json::to_string(&node).map_err(|e| e.to_string())?;
        if text.len() > crate::stream::MAX_LINE {
            return Err("单个组件超出 64 KiB".into());
        }
        text.push('\n');
        self.insert(&text, Origin::Editor)?;
        Ok(node.id)
    }

    /// An explicitly requested, independent generation on the current panel.
    /// Normal action responses keep their existing update-by-id semantics.
    pub fn begin_append(&mut self) -> Result<u64, String> {
        if self.owner != Owner::Model {
            return Err("请先连接原模型".into());
        }
        let id = self.begin_external(Owner::Model, "", false, None)?;
        self.stream.begin_append();
        Ok(id)
    }

    fn check_editable(&self) -> Result<(), String> {
        if self.can_stop() || self.confirmation.is_some() {
            return Err("请先完成或停止当前操作".into());
        }
        Ok(())
    }

    pub fn move_card(&mut self, id: &str, delta: i32) -> Result<(), String> {
        self.check_editable()?;
        self.replacement = None;
        if !self.stream.forest.move_sibling(id, delta) {
            return Err("卡片已在边缘或不存在".into());
        }
        Ok(())
    }

    pub fn delete_node(&mut self, id: &str) -> Result<(), String> {
        self.check_editable()?;
        self.replacement = None;
        if !self.stream.remove_node(id) {
            return Err("卡片不存在".into());
        }
        Ok(())
    }

    pub fn insert(&mut self, text: &str, origin: Origin) -> Result<(), String> {
        if self.replacement.is_some() && self.external.is_some() {
            return Err("正在重新设计，请先完成或停止生成".into());
        }
        self.replacement = None;
        if self.confirmation.is_some() || self.saving_locally() {
            return Err("请先完成确认或本机保存".into());
        }
        if text.trim().is_empty() {
            return Err("请填写 NDJSON".into());
        }
        if text.len() > 1024 * 1024 {
            return Err("每次最多粘贴 1 MiB".into());
        }
        // A local insertion owns a separate line boundary. Never concatenate it
        // with an agent's unfinished record.
        if self.external.is_some() || self.playback.is_some() {
            let lines = self.stream.trace.received;
            let errors = self.stream.trace.errors;
            self.stream.insert_local(text, origin);
            self.generation_lines += self.stream.trace.received - lines;
            self.generation_errors += self.stream.trace.errors - errors;
        } else {
            self.stream.append(text, origin);
        }
        if !self.can_stop() {
            self.state = State::Done;
        }
        Ok(())
    }

    pub fn insert_template(&mut self, plugin: &crate::templates::Plugin) -> Result<(), String> {
        self.check_editable()?;
        self.replacement = None;
        let instance = format!("t{}", uuid::Uuid::new_v4().simple());
        self.stream
            .insert_template(plugin, &instance, Origin::Editor)?;
        self.state = State::Done;
        Ok(())
    }
    pub fn inject_faults(&mut self) {
        let _ = self.insert(FAULTS, Origin::Fault);
    }
    pub fn snapshot(&self, include_nodes: bool) -> Value {
        let count = self.stream.forest.visible_count();
        let waiting_for = if self.confirmation.is_some() {
            Some("confirmation")
        } else if self.saving_locally() {
            Some("localSave")
        } else if self.pending_prompt.is_some() {
            Some("prompt")
        } else if self.busy.is_some() && self.external.is_none() && self.playback.is_none() {
            Some("action")
        } else {
            None
        };
        let next_seq = self
            .external
            .as_ref()
            .and_then(|lease| lease.ordered.as_ref())
            .map(|order| order.last + 1);
        let mut result = json!({"title":self.title,"state":format!("{:?}",self.state).to_lowercase(),
            "revision":self.revision, "epoch":self.epoch, "nextSeq":next_seq,
            "promptSeq":self.pending_prompt,"awaitingConfirmation":self.confirmation.is_some(),"waitingFor":waiting_for,
            "streamId":self.external_id(),"requestId":self.busy.as_ref().filter(|_| !self.saving_locally()).map(|r|r.request_id),
            "nodeCount":count,"pendingNodes":self.stream.forest.nodes.len().saturating_sub(count),"received":self.stream.trace.received,
            "characters":self.stream.trace.chars,"errors":self.stream.trace.errors,
            "partial":self.stream.in_line(),"cursor":self.seq});
        if include_nodes {
            result["nodes"] = json!(self.stream.forest.iter().collect::<Vec<_>>());
            if self.external.is_none() && self.playback.is_none() && !self.stream.in_line() {
                result["issues"] = json!(self.stream.forest.issues());
            }
        }
        result
    }
}
