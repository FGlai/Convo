//! Cross-node checks run against the assembled tree, without touching field
//! values. A subsequent append can repair a reference in either direction.
use super::{Forest, HashMap, Kind, Node};
use crate::{actions::form_bindings, analysis::projection};
use serde::Serialize;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    pub node_id: String,
    pub code: &'static str,
    pub message: String,
}

impl Forest {
    /// Report the first actionable problem for each attached node. A parent
    /// or source that is still in flight should be checked at the next boundary.
    pub fn issues(&self) -> Vec<Issue> {
        let fields = self.fields();
        self.iter()
            .filter(|node| self.attached(&node.id))
            .filter_map(|node| self.issue(node, &fields))
            .collect()
    }

    fn fields(&self) -> HashMap<String, &str> {
        self.iter()
            .filter_map(|node| {
                let path = node.bind()?;
                self.attached(&node.id)
                    .then(|| (path.into_owned(), node.binding_kind()))
            })
            .collect()
    }

    pub(crate) fn check_action(&self, node: &Node) -> Result<(), String> {
        if node.props.contains_key("context")
            && let Some(issue) = self.issue(node, &self.fields())
        {
            return Err(issue.message);
        }
        Ok(())
    }

    fn issue(&self, node: &Node, fields: &HashMap<String, &str>) -> Option<Issue> {
        let problem = |code, message: String| {
            Some(Issue {
                node_id: node.id.clone(),
                code,
                message: message.chars().take(180).collect(),
            })
        };
        for (label, path) in form_bindings(node) {
            let Some(kind) = fields.get(path) else {
                return problem(
                    "missing_field",
                    format!("「{label}」没有已挂载的输入控件，请检查 {path}"),
                );
            };
            if node.kind == Kind::Progress
                && node.text("aggregate") == "completion"
                && *kind != "toggle"
            {
                return problem("expected_toggle", format!("「{label}」需要引用开关"));
            }
        }
        let id = node.text("sourceId");
        if id.is_empty() {
            return None;
        }
        let Some(source) = self.nodes.get(id).filter(|_| self.attached(id)) else {
            return problem(
                "missing_source",
                format!("数据源 {id} 未挂载，请补充表格或本机保存按钮"),
            );
        };
        if let Err(message) = projection(node, source) {
            return problem("invalid_projection", message);
        }
        if source.kind == Kind::Button {
            for (label, key) in form_bindings(source) {
                let needs_date = label == node.text("dateColumn")
                    || (matches!(node.text("bucket"), "day" | "month") && label == node.text("x"));
                if needs_date && !matches!(fields.get(key).copied(), Some("date" | "datetime")) {
                    return problem(
                        "expected_date",
                        format!("「{label}」需要引用日期或日期时间控件"),
                    );
                }
            }
        }
        None
    }
}
