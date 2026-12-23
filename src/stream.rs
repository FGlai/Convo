//! Byte-oriented incremental NDJSON decoder and an id-indexed ordered forest.
use crate::protocol::{Kind, Model, Node};
mod edits;
mod semantics;
pub use edits::EditScope;
pub use semantics::Issue;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
};

pub const MAX_LINE: usize = 64 * 1024;
pub const MAX_NODES: usize = 1024;
pub const MAX_DEPTH: usize = 16;
const MAX_TRACE_BYTES: usize = 2 * 1024 * 1024;
const MAX_LINES: usize = 600;

#[derive(Clone, Default)]
pub struct Forest {
    pub nodes: HashMap<String, Node>,
    order: Vec<String>,
    children: HashMap<String, Vec<String>>,
}

impl Forest {
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &Node> {
        self.order.iter().filter_map(|id| self.nodes.get(id))
    }
    pub fn children(&self, parent: &str) -> &[String] {
        self.children
            .get(parent)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }
    pub fn roots(&self) -> &[String] {
        self.children("")
    }

    /// Nodes whose parent has not arrived can neither render nor submit.
    pub fn attached(&self, id: &str) -> bool {
        let Some(mut node) = self.nodes.get(id) else {
            return false;
        };
        while let Some(parent) = &node.parent_id {
            let Some(next) = self.nodes.get(parent) else {
                return false;
            };
            node = next;
        }
        true
    }

    /// Keep the sibling list authoritative for both the UI and saved snapshots.
    pub fn move_sibling(&mut self, id: &str, delta: i32) -> bool {
        let Some(node) = self.nodes.get(id) else {
            return false;
        };
        let Some(siblings) = self
            .children
            .get_mut(node.parent_id.as_deref().unwrap_or(""))
        else {
            return false;
        };
        let Some(index) = siblings.iter().position(|item| item == id) else {
            return false;
        };
        let target = index
            .saturating_add_signed(delta as isize)
            .min(siblings.len() - 1);
        if target == index {
            return false;
        }
        let item = siblings.remove(index);
        siblings.insert(target, item);
        true
    }

    fn remove_subtree(&mut self, id: &str) -> Option<HashSet<String>> {
        let parent = self.nodes.get(id)?.parent_id.as_deref().unwrap_or("");
        if let Some(children) = self.children.get_mut(parent) {
            children.retain(|child| child != id);
            if children.is_empty() {
                self.children.remove(parent);
            }
        }
        let mut bindings = HashSet::new();
        let mut queue = vec![id.to_owned()];
        while let Some(current) = queue.pop() {
            if let Some(node) = self.nodes.remove(&current)
                && let Some(bind) = node.bind()
            {
                bindings.insert(bind.into_owned());
            }
            if let Some(children) = self.children.remove(&current) {
                queue.extend(children);
            }
        }
        self.order.retain(|item| self.nodes.contains_key(item));
        Some(bindings)
    }

    fn height(&self, id: &str) -> usize {
        1 + self
            .children(id)
            .iter()
            .map(|child| self.height(child))
            .max()
            .unwrap_or_default()
    }

    pub fn can_attach(&self, node: &Node) -> Result<(), String> {
        if let Some(key) = node.bind()
            && let Some(conflict) = self.iter().find(|existing| {
                // A field being replaced is not another live editor. The
                // stream checks whether its draft fits the replacement.
                existing.bind().as_deref() == Some(key.as_ref())
                    && existing.binding_kind() != node.binding_kind()
                    && !(existing.id == node.id
                        && existing.kind == Kind::Field
                        && node.kind == Kind::Field)
            })
        {
            return Err(format!(
                "{} 与 {} 的数据类型不兼容（{} / {}），请保留原类型或使用独立路径",
                node.id,
                conflict.id,
                node.binding_kind(),
                conflict.binding_kind()
            ));
        }
        if !self.nodes.contains_key(&node.id) && self.nodes.len() >= MAX_NODES {
            return Err(format!("画布节点已达 {MAX_NODES} 个上限"));
        }
        if !node.kind.is_container() && !self.children(&node.id).is_empty() {
            return Err(format!("{} 已有子节点，需要容器类型", node.id));
        }
        let mut parent = node.parent_id.as_ref();
        let mut depth = self.height(&node.id);
        while let Some(id) = parent {
            if id == &node.id {
                return Err(format!("{} 形成循环引用", node.id));
            }
            depth += 1;
            if depth > MAX_DEPTH {
                return Err(format!("节点嵌套不能超过 {MAX_DEPTH} 层"));
            }
            let Some(p) = self.nodes.get(id) else { break }; // A future parent.
            if !p.kind.is_container() {
                return Err(format!("{id} 不是容器"));
            }
            parent = p.parent_id.as_ref();
        }
        Ok(())
    }

    /// Same-id replacements retain their sibling position. Moving a node never
    /// copies a subtree. Children may arrive before their parent.
    fn upsert(&mut self, node: Node) {
        let parent = node.parent_id.as_deref().unwrap_or("");
        let old = self.nodes.get(&node.id);
        if let Some(previous) = old {
            if previous.parent_id != node.parent_id {
                let key = previous.parent_id.as_deref().unwrap_or("");
                if let Some(children) = self.children.get_mut(key) {
                    children.retain(|id| id != &node.id);
                    if children.is_empty() {
                        self.children.remove(key);
                    }
                }
            }
        } else {
            self.order.push(node.id.clone());
        }
        if old.is_none_or(|n| n.parent_id != node.parent_id) {
            self.children
                .entry(parent.to_owned())
                .or_default()
                .push(node.id.clone());
        }
        self.nodes.insert(node.id.clone(), node);
    }

    /// At a message boundary, don't leave unresolved subtrees invisible.
    fn resolve_orphans(&mut self) -> Vec<String> {
        let orphans: Vec<_> = self
            .iter()
            .filter_map(|n| {
                n.parent_id
                    .as_ref()
                    .filter(|pid| !self.nodes.contains_key(*pid))
                    .map(|pid| (n.id.clone(), pid.clone()))
            })
            .collect();
        let mut messages = Vec::new();
        for (id, pid) in orphans {
            let mut node = self.nodes[&id].clone();
            node.parent_id = None;
            self.upsert(node);
            messages.push(format!("找不到父节点 {pid}，已将 {id} 移至画布"));
        }
        messages
    }

    pub fn export(&self) -> String {
        self.iter()
            .filter(|node| !node.id.starts_with('~'))
            .filter_map(|n| serde_json::to_string(n).ok())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Snapshots preserve the visible sibling order even after reparenting.
    pub fn snapshot(&self) -> String {
        fn visit(forest: &Forest, parent: &str, out: &mut String) {
            for id in forest.children(parent) {
                if !id.starts_with('~') {
                    let node = &forest.nodes[id];
                    if let Ok(line) = serde_json::to_string(node) {
                        out.push_str(&line);
                        out.push('\n');
                    }
                    visit(forest, id, out);
                }
            }
        }
        let mut out = String::new();
        visit(self, "", &mut out);
        out
    }

    pub fn visible_count(&self) -> usize {
        fn count(forest: &Forest, id: &str) -> usize {
            forest
                .children(id)
                .iter()
                .map(|child| 1 + count(forest, child))
                .sum()
        }
        count(self, "")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Scene,
    Action,
    Editor,
    Fault,
    Agent,
}

#[derive(Debug, Clone)]
pub struct Line {
    pub number: u64,
    pub kind: Kind,
    pub raw: Arc<str>,
    pub caption: Arc<str>,
    pub error: Option<String>,
    pub origin: Origin,
}

#[derive(Default)]
pub struct Trace {
    pub lines: VecDeque<Line>,
    pub chars: u64,
    pub received: u64,
    pub errors: u64,
    size: usize,
}

impl Trace {
    fn record(
        &mut self,
        raw: String,
        kind: Kind,
        caption: String,
        error: Option<String>,
        origin: Origin,
    ) {
        self.received += 1;
        self.size += raw.len();
        self.lines.push_back(Line {
            number: self.received,
            kind,
            raw: raw.into(),
            caption: caption.into(),
            error,
            origin,
        });
        while self.size > MAX_TRACE_BYTES || self.lines.len() > MAX_LINES {
            if let Some(first) = self.lines.pop_front() {
                self.size -= first.raw.len()
            }
        }
    }

    pub fn text(&self) -> String {
        let mut out = String::with_capacity(self.size + self.lines.len());
        for line in &self.lines {
            out.push_str(&line.raw);
            out.push('\n');
        }
        out
    }
}

struct Rejection {
    card: String,
    line: u64,
    count: u64,
}

struct TurnNode {
    origin: Origin,
    // A provider can request an instance by templateId without ever seeing
    // its local field definitions. Only direct wire nodes can be echoed back.
    expanded: bool,
}

/// UTF-8 stays in bytes until a full code point is present. A broken or huge
/// record is isolated to one line. Subsequent lines use a fresh buffer.
#[derive(Default)]
pub struct Stream {
    pub forest: Forest,
    pub model: Model,
    pub plugins: crate::templates::Registry,
    pub trace: Trace,
    pending: Vec<u8>,
    shown: usize,
    too_long: bool,
    pub last_id: Option<String>,
    // Keep only ids. Repeated streamed revisions collapse to the final value
    // even when the trace ring no longer contains the first part of the turn.
    turn_nodes: HashMap<String, TurnNode>,
    // The user may edit fields in any order, independently of their original
    // positions on the canvas. Keep the order in which this answer arrived.
    turn_order: Vec<String>,
    // Failed wire nodes have a separate diagnostic card, never a replacement
    // for the last valid node. A later correction with that id retires the card.
    rejected: HashMap<String, Rejection>,
    turn_start: u64,
    turn_repaired: u64,
    pub(crate) turn_issues: Vec<Issue>,
    editing: Option<edits::Batch>,
    edit_result: edits::ResultSummary,
    replies: HashMap<String, Node>,
    // Isolate the ids and bindings of a new generated block, even when the
    // model recycles the exact same ids in successive answers.
    append_scope: Option<AppendScope>,
    // Keep only the provider's rewritten lines (never expanded local defaults)
    // so a later follow-up can address an independently generated block.
    append_transcript: Option<String>,
}

struct AppendScope {
    prefix: String,
    ids: HashMap<String, String>,
    bindings: HashMap<String, String>,
}

impl AppendScope {
    fn new() -> Self {
        Self {
            prefix: format!("a{}", uuid::Uuid::new_v4().simple()),
            ids: HashMap::new(),
            bindings: HashMap::new(),
        }
    }

    fn map(&mut self, input: &str, binding: bool) -> String {
        // Keep member references in the same namespace as a template root.
        // A view may arrive before its source declaration in the stream.
        let member = if binding {
            input
                .strip_prefix('/')
                .and_then(|path| path.split_once('/'))
        } else {
            input.split_once('.')
        };
        if let Some((instance, suffix)) = member
            && crate::templates::valid_instance(instance)
            && suffix.len() <= if binding { 206 } else { 79 }
        {
            let root = self.map(instance, false);
            return if binding {
                format!("/{root}/{suffix}")
            } else {
                format!("{root}.{suffix}")
            };
        }
        let map = if binding {
            &mut self.bindings
        } else {
            &mut self.ids
        };
        let key = if binding { "/" } else { "" };
        let next = map.len();
        map.entry(input.to_owned())
            .or_insert_with(|| format!("{key}{}-{next}", self.prefix))
            .clone()
    }

    fn apply(&mut self, node: &mut Node) -> Result<(), String> {
        if self.ids.len() > MAX_NODES * 2 || self.bindings.len() > MAX_NODES * 2 {
            return Err("追加内容的引用数量过多".into());
        }
        node.id = self.map(&node.id, false);
        if let Some(parent) = &mut node.parent_id {
            *parent = self.map(parent, false);
        }
        if let Some(source) = node.props.get_mut("sourceId") {
            *source = self
                .map(source.as_str().ok_or("无效的数据源")?, false)
                .into();
        }
        if let Some(binding) = node.bind() {
            let new = self.map(&binding, true);
            node.props.insert("bind".into(), new.into());
        }
        if let Some(context) = node
            .props
            .get_mut("context")
            .and_then(serde_json::Value::as_object_mut)
        {
            for value in context.values_mut() {
                if let Some(s) = value.as_str()
                    && s.starts_with("@path:")
                    && let Some(old) = crate::protocol::path(s)
                {
                    *value = format!("@path:{}", self.map(&old, true)).into();
                }
            }
        }
        Ok(())
    }
}

impl Stream {
    pub(crate) fn can_attach(&self, node: &Node) -> Result<(), String> {
        self.forest.can_attach(node)?;
        if node.kind == Kind::Field
            && let Some(previous) = self.forest.nodes.get(&node.id)
            && previous.kind == Kind::Field
            && previous.binding_kind() != node.binding_kind()
            && let Some(key) = node.bind()
            && previous.bind().as_deref() == Some(key.as_ref())
        {
            let draft = self.model.get(&key);
            if draft.is_null() || draft == "" {
                return Ok(());
            }
            let fits = match node.binding_kind() {
                "number" => {
                    draft.is_number()
                        || draft
                            .as_str()
                            .is_some_and(|s| s.parse::<f64>().is_ok_and(f64::is_finite))
                }
                kind @ ("date" | "datetime") => draft
                    .as_str()
                    .is_some_and(|s| crate::protocol::valid_calendar_value(kind, s)),
                _ => !draft.is_array() && !draft.is_object(),
            };
            if !fits {
                return Err(format!(
                    "{} 的当前值不符合 {} 格式，已保留原控件和草稿。请先修改或清空该字段",
                    node.id,
                    node.binding_kind()
                ));
            }
        }
        Ok(())
    }

    pub(crate) fn begin_append(&mut self) {
        self.append_scope = Some(AppendScope::new());
        self.append_transcript = Some(String::new());
    }

    pub(crate) fn appending(&self) -> bool {
        self.append_scope.is_some()
    }

    pub fn take_append_transcript(&mut self) -> Option<String> {
        self.append_transcript.take()
    }

    /// Expand one declarative template, without interleaving wire input. All
    /// checks happen before the first change to the visible page.
    pub(crate) fn insert_template(
        &mut self,
        plugin: &crate::templates::Plugin,
        instance: &str,
        origin: Origin,
    ) -> Result<(), String> {
        let nodes = plugin.instantiate(instance)?;
        if let Some(root) = self.forest.nodes.get(instance) {
            if root.kind == Kind::Card && root.text("templateSource") == plugin.id {
                // Retries referring to the same instance keep edits and added children.
                let root = root.clone();
                let raw = serde_json::to_string(&root).map_err(|e| e.to_string())?;
                self.commit_node(root, raw, origin, true);
                return Ok(());
            }
            return Err("模板实例 ID 已被其他组件占用".into());
        }
        if self.forest.nodes.len() + nodes.len() > MAX_NODES
            || self.model.0.len() + nodes.iter().filter(|n| n.bind().is_some()).count() > MAX_NODES
        {
            return Err("画布已接近容量上限，请在新页面添加模板".into());
        }
        // Only a previously detached subtree can be grafted onto this new,
        // self-contained template. Validate its combined depth before mutation.
        let parents: HashMap<_, _> = nodes
            .iter()
            .map(|n| (n.id.as_str(), n.parent_id.as_deref()))
            .collect();
        for node in &nodes {
            if self.forest.children(&node.id).is_empty() {
                continue;
            }
            if !node.kind.is_container() {
                return Err(format!("{} 已有子节点，模板目标不是容器", node.id));
            }
            let mut depth = self.forest.height(&node.id);
            let mut parent = node.parent_id.as_deref();
            while let Some(id) = parent {
                depth += 1;
                if depth > MAX_DEPTH {
                    return Err(format!("节点嵌套不能超过 {MAX_DEPTH} 层"));
                }
                parent = parents[id];
            }
        }
        let mut prepared = Vec::with_capacity(nodes.len());
        for node in nodes {
            if self.forest.nodes.contains_key(&node.id)
                || node
                    .bind()
                    .is_some_and(|key| self.model.0.contains_key(key.as_ref()))
            {
                return Err("模板与当前页的节点或字段冲突，请更换实例 ID".into());
            }
            let raw = serde_json::to_string(&node).map_err(|e| e.to_string())?;
            if raw.len() > MAX_LINE {
                return Err("模板节点过长".into());
            }
            prepared.push((node, raw));
        }
        for (node, raw) in prepared {
            if origin == Origin::Editor {
                self.trace.chars += raw.chars().count() as u64 + 1;
            }
            self.commit_node(node, raw, origin, true);
        }
        Ok(())
    }

    pub(crate) fn remove_node(&mut self, id: &str) -> bool {
        let Some(mut removed) = self.forest.remove_subtree(id) else {
            return false;
        };
        for node in self.forest.iter() {
            if let Some(key) = node.bind() {
                removed.remove(key.as_ref());
            }
        }
        self.model.0.retain(|key, _| !removed.contains(key));
        self.turn_nodes
            .retain(|item, _| self.forest.nodes.contains_key(item));
        self.turn_order
            .retain(|id| self.turn_nodes.contains_key(id));
        self.rejected
            .retain(|_, failure| self.forest.nodes.contains_key(&failure.card));
        if self
            .last_id
            .as_ref()
            .is_some_and(|item| !self.forest.nodes.contains_key(item))
        {
            self.last_id = self.forest.iter().next_back().map(|n| n.id.clone());
        }
        true
    }

    pub(crate) fn begin_turn(&mut self) {
        self.cancel_edits();
        self.edit_result = Default::default();
        self.replies.clear();
        self.turn_nodes.clear();
        self.turn_order.clear();
        self.turn_start = self.trace.received;
        self.turn_repaired = 0;
        self.turn_issues.clear();
    }

    /// Keep the raw trace immutable, but distinguish historical failures from
    /// errors still requiring a fix at the end of the current model response.
    pub(crate) fn unresolved(&self, baseline: u64) -> u64 {
        self.trace
            .errors
            .saturating_sub(baseline)
            .saturating_sub(self.turn_repaired)
    }

    /// When the producer corrected itself, only the final accepted definitions
    /// are suitable for replay. Omit locally expanded plugins and private edits.
    pub fn corrected_transcript(&self) -> Option<String> {
        if self.turn_repaired == 0 {
            return None;
        }
        let mut text = String::new();
        for node in self.wire_nodes() {
            text.push_str(&serde_json::to_string(node).ok()?);
            text.push('\n');
            if text.len() > crate::model::Dialog::LIMIT {
                break;
            }
        }
        Some(text)
    }

    fn rejected_id(raw: &str) -> Option<String> {
        let value: serde_json::Value =
            serde_json::from_str(raw.trim_start_matches('\u{feff}')).ok()?;
        let id = value["id"].as_str()?;
        crate::protocol::valid_id(id).then(|| id.to_owned())
    }

    fn track_rejection(&mut self, raw: &str) {
        let Some(card) = self.last_id.as_ref().filter(|id| id.starts_with("~error-")) else {
            return;
        };
        let Some(id) = Self::rejected_id(raw) else {
            return;
        };
        let mut count = 1;
        if let Some(previous) = self.rejected.remove(&id) {
            self.forest.remove_subtree(&previous.card);
            if previous.line > self.turn_start {
                count += previous.count;
            }
        }
        self.rejected.insert(
            id,
            Rejection {
                card: card.clone(),
                line: self.trace.received + 1,
                count,
            },
        );
    }

    /// Only diagnostics attributable to this provider's own protocol lines.
    /// General attachment errors can name private controls from a local page.
    pub(crate) fn wire_feedback(&self) -> impl Iterator<Item = String> + '_ {
        self.edit_result
            .failure
            .clone()
            .into_iter()
            .chain(
                self.trace
                    .lines
                    .iter()
                    .filter(|line| {
                        line.number > self.turn_start
                            && line.error.is_some()
                            && matches!(line.origin, Origin::Agent | Origin::Action)
                            && (self.turn_repaired == 0
                                || Self::rejected_id(&line.raw).is_none_or(|id| {
                                    !self.turn_nodes.contains_key(&id)
                                        || self
                                            .rejected
                                            .get(&id)
                                            .is_some_and(|r| r.line == line.number)
                                }))
                    })
                    .map(
                        |line| match Node::parse(line.raw.trim_start_matches('\u{feff}')) {
                            Err(problem) => problem,
                            Ok(node) => {
                                format!("{} · 未挂载，请检查父节点、绑定类型和模板引用", node.id)
                            }
                        },
                    ),
            )
            .chain(self.turn_issues.iter().map(|issue| {
                // A referenced local source can have private names or labels.
                let reason = match issue.code {
                    "expected_date" => "请引用日期或日期时间控件".to_owned(),
                    _ => issue.message.clone(),
                };
                format!("{} · {reason}", issue.node_id)
            }))
    }

    /// Stable final definitions for the most recent producer turn. User
    /// insertions and unsent drafts are deliberately excluded.
    pub fn turn_nodes(&self) -> impl Iterator<Item = &Node> {
        self.turn_order.iter().filter_map(|id| {
            self.replies.get(id).or_else(|| {
                self.forest
                    .nodes
                    .get(id)
                    .filter(|_| self.forest.attached(id))
            })
        })
    }

    pub(crate) fn wire_nodes(&self) -> impl Iterator<Item = &Node> {
        self.turn_nodes()
            .filter(|node| {
                self.turn_nodes
                    .get(&node.id)
                    .is_some_and(|turn| !turn.expanded)
            })
            .chain(
                self.edit_result
                    .relocated
                    .iter()
                    .filter(|id| !self.turn_nodes.contains_key(*id))
                    .filter_map(|id| self.forest.nodes.get(id)),
            )
    }

    pub fn action_results(&self) -> serde_json::Value {
        let mut results = serde_json::Map::new();
        for node in self.forest.iter().filter(|node| {
            self.turn_nodes
                .get(&node.id)
                .is_some_and(|turn| turn.origin == Origin::Action)
        }) {
            if node.bind().is_some()
                || matches!(node.kind, Kind::Button | Kind::Row | Kind::Divider)
            {
                continue;
            }
            results.insert(
                node.id.clone(),
                serde_json::Value::Object(node.props.clone()),
            );
        }
        serde_json::Value::Object(results)
    }

    pub fn from_snapshot(text: &str, fields: Model) -> Result<Self, String> {
        let mut stream = Stream::default();
        // A canonical saved node can grow past the wire limit when optional
        // properties (e.g. parentId:null) are serialized or numbers normalized.
        // Parse it as a complete record while keeping all structural checks.
        for line in text.split_inclusive('\n') {
            let raw = line.trim_end_matches('\n');
            if raw.len() > 2 * MAX_LINE || stream.trace.received >= MAX_NODES as u64 {
                return Err("历史面板超出容量，已保留当前画布".into());
            }
            stream.trace.chars += line.chars().count() as u64;
            stream.pending.extend_from_slice(raw.as_bytes());
            stream.shown = raw.len();
            stream.emit(Origin::Agent);
        }
        stream.finish(Origin::Agent);
        if stream.trace.errors != 0 || (!text.is_empty() && stream.forest.roots().is_empty()) {
            return Err("历史面板内容无效，已保留当前画布".into());
        }
        for (key, value) in fields.0 {
            stream.model.set(&key, value);
        }
        if stream.model.0.len() > MAX_NODES {
            return Err("历史面板字段超过上限".into());
        }
        Ok(stream)
    }

    pub fn partial(&self) -> &str {
        std::str::from_utf8(&self.pending[..self.shown]).unwrap_or("")
    }
    pub fn in_line(&self) -> bool {
        !self.pending.is_empty() || self.too_long
    }

    pub fn push(&mut self, input: &[u8], origin: Origin) {
        for part in input.split_inclusive(|b| *b == b'\n') {
            let newline = part.last() == Some(&b'\n');
            let data = &part[..part.len() - usize::from(newline)];
            let remaining = MAX_LINE.saturating_sub(self.pending.len());
            if data.len() > remaining {
                self.too_long = true;
                self.trace.chars +=
                    String::from_utf8_lossy(&data[remaining..]).chars().count() as u64;
            }
            self.pending
                .extend_from_slice(&data[..remaining.min(data.len())]);
            let tail = &self.pending[self.shown..];
            let valid = match std::str::from_utf8(tail) {
                Ok(complete) => complete,
                Err(e) => std::str::from_utf8(&tail[..e.valid_up_to()]).unwrap_or_default(),
            };
            self.shown += valid.len();
            self.trace.chars += valid.chars().count() as u64;
            if newline {
                self.trace.chars += 1;
                self.emit(origin);
            }
        }
    }

    pub fn finish(&mut self, origin: Origin) {
        if self.in_line() {
            self.emit(origin);
        }
        self.append_scope = None;
        for message in self.forest.resolve_orphans() {
            self.error(&message);
        }
        if origin == Origin::Agent {
            self.apply_edits();
        }
        if matches!(origin, Origin::Agent | Origin::Action) {
            // Wait for the whole response. A view may arrive before its source.
            self.turn_issues = self
                .forest
                .issues()
                .into_iter()
                .filter(|issue| {
                    self.turn_nodes
                        .get(&issue.node_id)
                        .is_some_and(|turn| !turn.expanded)
                })
                .collect();
        }
    }

    /// A transport can fail half way through an object. Preserve valid error
    /// messages sent without a final LF, but never apply a truncated tail.
    pub fn finish_failed(&mut self, origin: Origin) {
        self.cancel_edits();
        if self.too_long
            || self.shown != self.pending.len()
            || serde_json::from_str::<serde_json::Value>(
                self.partial().trim_start_matches('\u{feff}'),
            )
            .is_err()
        {
            self.discard_partial();
        }
        self.finish(origin);
    }

    pub fn discard_partial(&mut self) {
        self.pending.clear();
        self.shown = 0;
        self.too_long = false;
    }

    fn error(&mut self, message: &str) {
        self.trace.errors += 1;
        let mut n = Node::error(self.trace.errors, message);
        if self.forest.nodes.len() >= MAX_NODES {
            n.id = "~limit".into();
        }
        self.last_id = Some(n.id.clone());
        self.forest.upsert(n);
    }

    fn commit_node(&mut self, node: Node, raw: String, origin: Origin, expanded: bool) {
        let caption = node_caption(&node);
        let kind = node.kind;
        self.model.initialize(&node);
        self.last_id = Some(node.id.clone());
        if matches!(origin, Origin::Action | Origin::Agent) {
            self.keep_updated_node(&node.id);
            if !expanded && let Some(failure) = self.rejected.remove(&node.id) {
                self.forest.remove_subtree(&failure.card);
                if failure.line > self.turn_start {
                    self.turn_repaired += failure.count;
                }
            }
            if self
                .turn_nodes
                .insert(node.id.clone(), TurnNode { origin, expanded })
                .is_none()
            {
                self.turn_order.push(node.id.clone());
            }
        } else {
            self.keep_local_node(&node.id);
            if self.turn_nodes.remove(&node.id).is_some() {
                self.turn_order.retain(|id| *id != node.id);
            }
        }
        self.forest.upsert(node);
        self.trace.record(raw, kind, caption, None, origin);
    }

    fn emit(&mut self, origin: Origin) {
        let bytes = std::mem::take(&mut self.pending);
        let invalid = self.shown != bytes.len();
        if invalid {
            self.trace.chars += String::from_utf8_lossy(&bytes[self.shown..])
                .chars()
                .count() as u64;
        }
        let huge = self.too_long;
        self.discard_partial();
        let mut raw = String::from_utf8_lossy(&bytes).into_owned();
        if raw.ends_with('\r') {
            raw.pop();
        }
        if raw.trim().is_empty() && !huge {
            return;
        }
        let result = if huge {
            Err(format!("单行超过 {} KiB，已截断", MAX_LINE / 1024))
        } else if invalid {
            Err("无效的 UTF-8 字节".to_string())
        } else {
            self.decode_node(raw.trim_start_matches('\u{feff}'), origin)
                .and_then(|decoded| {
                    let Some(mut node) = decoded else {
                        return Ok(());
                    };
                    if origin == Origin::Agent
                        && let Some(scope) = &mut self.append_scope
                    {
                        scope.apply(&mut node)?;
                        raw = serde_json::to_string(&node).map_err(|e| e.to_string())?;
                        if raw.len() > MAX_LINE {
                            return Err("追加的组件超过 64 KiB".into());
                        }
                        if let Some(reply) = &mut self.append_transcript
                            && reply.len() <= crate::model::Dialog::LIMIT
                        {
                            reply.push_str(&raw);
                            reply.push('\n');
                        }
                    }
                    if node.props.contains_key("templateId") {
                        if node.kind != Kind::Card
                            || node.parent_id.is_some()
                            || node.props.len() != 1
                        {
                            return Err("模板入口必须是仅包含 templateId 的顶层卡片".into());
                        }
                        let plugin = self
                            .plugins
                            .for_agent(node.text("templateId"))
                            .ok_or("模板不存在或未向 Agent 开放")?
                            .clone();
                        return self.insert_template(&plugin, &node.id, origin);
                    }
                    self.can_attach(&node)?;
                    if self.model.0.len() >= MAX_NODES
                        && node
                            .bind()
                            .is_some_and(|key| !self.model.0.contains_key(key.as_ref()))
                    {
                        return Err("本地字段已达上限".into());
                    }
                    self.commit_node(node, std::mem::take(&mut raw), origin, false);
                    Ok(())
                })
        };
        match result {
            Ok(()) => (),
            Err(message) => {
                self.error(&message);
                if matches!(origin, Origin::Agent | Origin::Action) && self.append_scope.is_none() {
                    self.track_rejection(&raw);
                }
                self.trace
                    .record(raw, Kind::Error, message.clone(), Some(message), origin);
            }
        }
    }

    pub fn append(&mut self, text: &str, origin: Origin) {
        self.push(text.as_bytes(), origin);
        self.finish(origin);
    }

    pub(crate) fn insert_local(&mut self, text: &str, origin: Origin) {
        let saved = (std::mem::take(&mut self.pending), self.shown, self.too_long);
        self.discard_partial();
        self.push(text.as_bytes(), origin);
        if self.in_line() {
            self.emit(origin);
        }
        (self.pending, self.shown, self.too_long) = saved;
    }

    pub fn last_prose(&self) -> Option<&str> {
        self.last_id
            .as_ref()
            .and_then(|id| self.forest.nodes.get(id))
            .and_then(|node| match node.kind {
                Kind::Text | Kind::Quote => Some(node.text("text")),
                Kind::Error | Kind::Alert => Some(node.text("message")),
                _ => None,
            })
    }
}

fn node_caption(node: &Node) -> String {
    let title = [
        "message", "text", "title", "label", "name", "subtitle", "legend",
    ]
    .into_iter()
    .map(|name| node.text(name).trim())
    .find(|value| !value.is_empty())
    .unwrap_or_else(|| {
        if node.kind == Kind::Chart && node.text("chartStyle") == "bar" {
            return "柱状图";
        }
        crate::catalog::CATALOG
            .iter()
            .find(|template| template.kind == node.kind)
            .map_or("组件", |template| template.name.as_str())
    });
    match node.kind {
        Kind::Progress if node.text("aggregate") == "completion" => {
            format!("{title} · 跟随勾选更新")
        }
        Kind::Chart | Kind::Table | Kind::Metric if !node.text("sourceId").is_empty() => {
            format!("{title} · 随数据更新")
        }
        Kind::Progress => format!("{title} · {}%", node.number("value").unwrap_or_default()),
        Kind::Metric if node.props.contains_key("value") => {
            format!("{title} · {}", node.label("value"))
        }
        Kind::List => format!("{title} · {} 项", node.array("items").len()),
        Kind::Chart => format!("{title} · {} 组数据", node.array("data").len()),
        Kind::Table => format!("{title} · {} 行", node.array("rows").len()),
        _ => title.to_owned(),
    }
}
