use super::{Forest, Kind, MAX_NODES, Node, Origin, Stream};
use crate::protocol::valid_id;
use serde_json::Value;
use std::collections::HashSet;

pub struct EditScope {
    pub(crate) targets: HashSet<String>,
    pub(crate) known_nodes: HashSet<String>,
    pub(crate) trim_prose: bool,
    pub(crate) chat_only: bool,
    pub(crate) question: bool,
}

enum Operation {
    Remove(String),
    Move {
        id: String,
        parent: Option<String>,
        before: Option<String>,
    },
}

pub(super) struct Batch {
    scope: EditScope,
    changes: Vec<Operation>,
    baseline: u64,
}

#[derive(Default)]
pub(super) struct ResultSummary {
    pub(super) failure: Option<String>,
    pub(super) relocated: HashSet<String>,
    removed: usize,
    moved: usize,
}

fn reference(value: &Value) -> Result<Option<String>, String> {
    match value {
        Value::Null => Ok(None),
        Value::String(id) if valid_id(id) => Ok(Some(id.clone())),
        _ => Err("请使用有效的组件 ID 或 null".into()),
    }
}

impl Forest {
    fn relocate(
        &mut self,
        id: &str,
        parent: Option<String>,
        before: Option<String>,
    ) -> Result<(), String> {
        let mut node = self.nodes.get(id).ok_or("无法移动不存在的组件")?.clone();
        if let Some(target) = &parent
            && !self.attached(target)
        {
            return Err(format!("{id} · 目标容器不存在"));
        }
        node.parent_id = parent.clone();
        self.can_attach(&node)?;
        self.upsert(node);
        let siblings = self
            .children
            .get_mut(parent.as_deref().unwrap_or(""))
            .unwrap();
        siblings.retain(|key| key != id);
        let position = if let Some(anchor) = before {
            siblings
                .iter()
                .position(|key| key == &anchor)
                .ok_or_else(|| format!("{id} · beforeId 必须是同一容器下的其他组件"))?
        } else {
            siblings.len()
        };
        siblings.insert(position, id.to_owned());
        Ok(())
    }
}

impl Batch {
    fn apply(self, stream: &mut Stream) -> Result<ResultSummary, String> {
        let mut result = ResultSummary::default();
        if self.changes.is_empty() || stream.trace.received == stream.turn_start {
            return Ok(result);
        }
        if stream.unresolved(self.baseline) > 0
            || stream.turn_nodes().any(|node| node.kind == Kind::Error)
        {
            return Err("其他组件未通过校验，本轮移除和移动操作未应用".into());
        }
        let mut next = stream.forest.clone();
        let allowed = |id: &str| {
            self.scope.targets.contains(id)
                || stream.turn_nodes.get(id).is_some_and(|turn| !turn.expanded)
        };
        let mut remove = Vec::new();
        for change in self.changes {
            match change {
                Operation::Remove(id) => remove.push(id),
                Operation::Move { id, parent, before } => {
                    if !allowed(&id) || parent.iter().chain(&before).any(|key| !allowed(key)) {
                        return Err("移动目标不在本轮可编辑范围内".into());
                    }
                    next.relocate(&id, parent, before)?;
                    if self.scope.known_nodes.contains(&id) {
                        result.relocated.insert(id);
                    }
                    result.moved += 1;
                }
            }
        }
        let mut requested = HashSet::new();
        for id in remove {
            if !requested.insert(id.clone()) {
                continue;
            }
            if !self.scope.targets.contains(&id) {
                return Err(format!("{id} · 请使用当前页的可编辑组件 ID"));
            }
            next.remove_subtree(&id);
        }
        for node in stream
            .forest
            .iter()
            .filter(|node| !next.nodes.contains_key(&node.id))
        {
            if !self.scope.targets.contains(&node.id) {
                return Err("待移除的容器内还有本机或新增内容，请先移出需要保留的组件".into());
            }
            result.removed += 1;
        }
        if result.removed > 0 && next.iter().all(|node| node.id.starts_with('~')) {
            return Err("移除全部内容请直接输入「清空画布」或「重新设计本页」".into());
        }
        let previous = stream.forest.issues();
        if let Some(issue) = next.issues().into_iter().find(|issue| {
            !previous
                .iter()
                .any(|old| old.node_id == issue.node_id && old.message == issue.message)
        }) {
            let target = if allowed(&issue.node_id) {
                &issue.node_id
            } else {
                "其他组件"
            };
            return Err(format!(
                "移除或移动会使 {target} 引用失效，请同时修改关联组件"
            ));
        }
        stream.rejected.retain(|id, failure| {
            if stream.forest.nodes.contains_key(id) && !next.nodes.contains_key(id) {
                next.remove_subtree(&failure.card);
                false
            } else {
                true
            }
        });
        stream.forest = next;
        stream
            .turn_nodes
            .retain(|id, _| stream.forest.nodes.contains_key(id));
        stream
            .turn_order
            .retain(|id| stream.turn_nodes.contains_key(id) || stream.replies.contains_key(id));
        if stream
            .last_id
            .as_ref()
            .is_some_and(|id| !stream.forest.nodes.contains_key(id))
        {
            stream.last_id = None;
        }
        Ok(result)
    }
}

impl Stream {
    pub(crate) fn enable_edits(&mut self, scope: EditScope) {
        let mut changes = Vec::new();
        if scope.trim_prose && scope.chat_only {
            for node in self.forest.iter().filter(|node| {
                node.kind == Kind::Text
                    && node.text("variant") == "agent"
                    && node.id.starts_with("reply-")
                    && scope.targets.contains(&node.id)
            }) {
                changes.push(Operation::Remove(node.id.clone()));
            }
        }
        self.editing = Some(Batch {
            scope,
            changes,
            baseline: self.trace.errors,
        });
    }

    pub(crate) fn cancel_edits(&mut self) {
        self.editing = None;
    }

    pub(super) fn keep_local_node(&mut self, id: &str) {
        if let Some(batch) = &mut self.editing {
            batch.scope.targets.remove(id);
        }
    }

    pub(super) fn keep_updated_node(&mut self, id: &str) {
        if let Some(batch) = &mut self.editing {
            batch
                .changes
                .retain(|change| !matches!(change, Operation::Remove(key) if key == id));
        }
    }

    pub fn edit_summary(&self) -> Option<String> {
        let result = &self.edit_result;
        let mut parts = Vec::new();
        if result.removed > 0 {
            parts.push(format!("已移除 {} 个组件", result.removed));
        }
        if result.moved > 0 {
            parts.push(format!("已移动 {} 个组件", result.moved));
        }
        (!parts.is_empty()).then(|| parts.join("，"))
    }

    pub(crate) fn edit_failure(&self) -> Option<&str> {
        self.edit_result.failure.as_deref()
    }

    pub(super) fn apply_edits(&mut self) {
        if let Some(batch) = self.editing.take() {
            match batch.apply(self) {
                Ok(result) => self.edit_result = result,
                Err(problem) => {
                    self.trace.errors += 1;
                    self.edit_result.failure = Some(problem);
                }
            }
        }
    }

    pub(super) fn decode_node(
        &mut self,
        line: &str,
        origin: Origin,
    ) -> Result<Option<Node>, String> {
        let Some(batch) = self.editing.as_mut().filter(|_| origin == Origin::Agent) else {
            return Node::parse(line).map(Some);
        };
        let value: Value = serde_json::from_str(line)
            .map_err(|error| format!("JSON 格式错误 · 第 {} 列", error.column()))?;
        let kind = value["type"].as_str().unwrap_or_default();
        let op = value["op"].as_str().unwrap_or(kind);
        let id = value["id"].as_str().unwrap_or_default();
        let blank = batch.scope.trim_prose
            && kind == "text"
            && value["props"].is_object()
            && (value["props"]["text"].is_null()
                || value["props"]["text"]
                    .as_str()
                    .is_some_and(|text| text.trim().is_empty()))
            && self
                .forest
                .nodes
                .get(id)
                .is_some_and(|node| node.kind == Kind::Text);
        if blank || matches!(op, "remove" | "delete" | "move") {
            if !valid_id(id) || batch.changes.len() >= MAX_NODES * 2 {
                return Err("无效的编辑 ID 或操作数量超限".into());
            }
            let (operation, caption) = if op == "move" {
                if value.get("parentId").is_none() {
                    return Err(format!("{id} · 移动时请指定 parentId，顶层使用 null"));
                }
                let parent = reference(&value["parentId"])?;
                let before =
                    reference(value.get("beforeId").unwrap_or(&value["props"]["beforeId"]))?;
                (
                    Operation::Move {
                        id: id.to_owned(),
                        parent,
                        before,
                    },
                    format!("移动 · {id}"),
                )
            } else {
                (Operation::Remove(id.to_owned()), format!("移除 · {id}"))
            };
            batch.changes.push(operation);
            self.trace
                .record(line.into(), Kind::Text, caption, None, origin);
            return Ok(None);
        }
        let node = Node::from_value(&value)?;
        if batch.scope.chat_only
            && node.kind == Kind::Text
            && ((node.id.starts_with("reply-") && node.text("variant") == "agent")
                || (batch.scope.question
                    && node
                        .parent_id
                        .as_ref()
                        .is_none_or(|parent| batch.scope.targets.contains(parent))))
            && !self.forest.nodes.contains_key(&node.id)
        {
            if self.replies.len() >= MAX_NODES {
                return Err("对话段落过多".into());
            }
            if !self.replies.contains_key(&node.id) {
                self.turn_order.push(node.id.clone());
            }
            self.trace.record(
                line.to_owned(),
                Kind::Text,
                super::node_caption(&node),
                None,
                origin,
            );
            self.replies.insert(node.id.clone(), node);
            return Ok(None);
        }
        Ok(Some(node))
    }
}
