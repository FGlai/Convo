//! Declarative plugins use exactly the same nodes as streamed interfaces.
//! A pack is data, never a program. Loading it does not create UI or run actions.
use crate::{
    actions::SAVE_LOCAL_FORM,
    protocol::{Kind, Node, path},
    stream::{Forest, MAX_LINE, Origin, Stream},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Read,
    path::Path,
    sync::{Arc, LazyLock},
};

use super::{MAX_TEMPLATE_BYTES, MAX_TEMPLATES};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Pack {
    schema_version: u32,
    pub templates: Vec<Plugin>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Plugin {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub description: String,
    /// Optional short launcher label. Full names and ids always work.
    #[serde(default)]
    pub quick_label: Option<String>,
    #[serde(default = "default_icon")]
    pub icon: String,
    #[serde(default)]
    pub agent_visible: bool,
    nodes: Vec<Node>,
}

fn default_icon() -> String {
    "blocks".into()
}

pub(crate) fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 48
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}

impl Pack {
    /// Capture the definitions in display order. There is deliberately no
    /// access to the live model, submitted records, history or provider here.
    pub(super) fn from_page(name: &str, forest: &Forest, public: bool) -> Result<String, String> {
        let snapshot = forest.snapshot();
        if snapshot.is_empty() || snapshot.len() > MAX_TEMPLATE_BYTES {
            return Err("请选择有内容且不超过 256 KiB 的页面".into());
        }
        let mut nodes: Vec<Node> = snapshot
            .lines()
            .map(Node::parse)
            .collect::<Result<_, _>>()?;
        let wrap = nodes.iter().filter(|n| n.parent_id.is_none()).count() != 1
            || nodes[0].kind != Kind::Card;
        // Regenerate short identifiers so repeated capture never builds up
        // prefixes from a previous expansion. Keep shared bindings shared.
        let ids: HashMap<_, _> = nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id.clone(), format!("n{}", i + 1)))
            .collect();
        let mut bindings = HashMap::new();
        for n in &nodes {
            if let Some(key) = n.bind() {
                let next = bindings.len() + 1;
                bindings
                    .entry(key.into_owned())
                    .or_insert_with(|| format!("/f{next}"));
            }
        }
        for n in &mut nodes {
            if !n.text("actionId").is_empty() && n.text("actionId") != SAVE_LOCAL_FORM {
                return Err(
                    "此页面包含外部或模拟动作。请保留本机保存按钮，或将原面板加入工作台".into(),
                );
            }
            n.id = ids[&n.id].clone();
            n.parent_id = n
                .parent_id
                .as_ref()
                .map(|p| ids[p].clone())
                .or_else(|| wrap.then(|| "page".to_owned()));
            n.props.remove("templateSource");
            if let Some(source) = n.props.get_mut("sourceId") {
                let id = source
                    .as_str()
                    .and_then(|s| ids.get(s))
                    .ok_or("缺少视图的数据源")?;
                *source = id.clone().into();
            }
            if let Some(key) = n.bind() {
                let key = bindings[key.as_ref()].clone();
                n.props.insert("bind".into(), key.into());
            }
            if let Some(ctx) = n.props.get_mut("context").and_then(Value::as_object_mut) {
                for value in ctx.values_mut() {
                    let key = value
                        .as_str()
                        .filter(|s| s.starts_with("@path:"))
                        .and_then(path)
                        .and_then(|key| bindings.get(key.as_ref()))
                        .ok_or("模板参数只能引用本页字段")?;
                    *value = format!("@path:{key}").into();
                }
            }
            if matches!(n.kind, Kind::Field | Kind::Toggle) {
                n.props.remove("value");
            }
            if n.kind == Kind::List
                && let Some(items) = n.props.get_mut("items").and_then(Value::as_array_mut)
            {
                for item in items {
                    if let Some(done) = item.get_mut("done") {
                        *done = false.into();
                    }
                }
            }
        }
        if wrap {
            nodes.insert(
                0,
                Node {
                    id: "page".into(),
                    parent_id: None,
                    kind: Kind::Card,
                    props: serde_json::Map::from_iter([("title".into(), name.into())]),
                },
            );
        }
        let id = format!("user-{}", uuid::Uuid::new_v4().simple());
        let pack = json!({"schemaVersion":1, "templates":[{
            "id":id, "name":name, "agentVisible":public, "nodes":nodes
        }]});
        let text = serde_json::to_string_pretty(&pack).map_err(|e| e.to_string())?;
        Self::parse(&text)?;
        Ok(text)
    }

    pub fn read(file: &Path) -> Result<Self, String> {
        let mut text = String::new();
        fs::File::open(file)
            .and_then(|f| {
                f.take(MAX_TEMPLATE_BYTES as u64 + 1)
                    .read_to_string(&mut text)
            })
            .map_err(|_| "无法读取 UTF-8 模板插件")?;
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        if text.len() > MAX_TEMPLATE_BYTES {
            return Err("模板插件最多 256 KiB".into());
        }
        let pack: Self = serde_json::from_str(text.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("模板插件格式错误 · {e}"))?;
        if pack.schema_version != 1 || !(1..=MAX_TEMPLATES).contains(&pack.templates.len()) {
            return Err("需要 schemaVersion 1 及 1–64 个模板".into());
        }
        let mut ids = HashSet::new();
        for item in &pack.templates {
            if !ids.insert(&item.id) {
                return Err(format!("重复的模板标识 {}", item.id));
            }
            item.validate()
                .map_err(|error| format!("{} · {error}", item.id))?;
        }
        Ok(pack)
    }
}

impl Plugin {
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    pub fn required_fields(&self) -> impl Iterator<Item = &str> {
        self.nodes
            .iter()
            .filter(|n| n.text("actionId") == SAVE_LOCAL_FORM)
            .flat_map(|n| n.array("required").iter().filter_map(Value::as_str))
    }

    fn validate(&self) -> Result<(), String> {
        let short_name = |s: &str| {
            !s.trim().is_empty() && s.chars().count() <= 48 && !s.chars().any(char::is_control)
        };
        if !identifier(&self.id)
            || !identifier(&self.icon)
            || !short_name(&self.name)
            || self.quick_label.as_deref().is_some_and(|label| {
                !short_name(label) || label.trim() != label || label.chars().count() > 4
            })
            || self.aliases.len() > 12
            || self.aliases.iter().any(|s| !short_name(s))
            || self.description.chars().count() > 300
        {
            return Err("模板标识、图标、名称、别名或简介无效".into());
        }
        let roots: Vec<_> = self
            .nodes
            .iter()
            .filter(|n| n.parent_id.is_none())
            .collect();
        if roots.len() != 1 || roots[0].kind != Kind::Card {
            return Err("一个模板需要一张顶层卡片".into());
        }
        for node in &self.nodes {
            node.validate()?;
            if node.props.contains_key("templateId") || node.props.contains_key("templateSource") {
                return Err("模板不可嵌套引用其他模板".into());
            }
            if !node.text("actionId").is_empty()
                && (node.kind != Kind::Button || node.text("actionId") != SAVE_LOCAL_FORM)
            {
                return Err("插件仅支持本机保存动作".into());
            }
            let context = node.props.get("context").and_then(Value::as_object);
            let mut seen = HashSet::new();
            for (label, reference) in context.into_iter().flatten() {
                if !short_name(label) || label.trim() != label {
                    return Err(format!("{} 的字段名应为 1–48 个字符且首尾无空格", node.id));
                }
                let key = reference
                    .as_str()
                    .filter(|s| s.starts_with("@path:"))
                    .and_then(path)
                    .ok_or("插件参数必须引用模板内的 @path: 字段")?;
                if !seen.insert(key) {
                    return Err(format!("{} 的字段引用重复", node.id));
                }
            }
        }
        // Validate the complete tree and maximum-size namespace before it ever
        // enters a live stream. This also catches orphans, cycles and repeated IDs.
        let nodes = self.instantiate(&"x".repeat(48))?;
        let mut stream = Stream::default();
        for node in nodes {
            let raw = serde_json::to_string(&node).map_err(|e| e.to_string())?;
            if raw.len() > MAX_LINE {
                return Err("单个组件超过 64 KiB".into());
            }
            stream.push(raw.as_bytes(), Origin::Editor);
            stream.push(b"\n", Origin::Editor);
        }
        stream.finish(Origin::Editor);
        if stream.trace.errors != 0 || stream.forest.nodes.len() != self.nodes.len() {
            return Err("模板节点重复或父子结构无效".into());
        }
        if let Some(issue) = stream.forest.issues().first() {
            let id = issue
                .node_id
                .split_once('.')
                .map_or(&self.id[..], |(_, id)| id);
            return Err(format!("{id} · {}", issue.message));
        }
        Ok(())
    }

    /// All references are scoped, including derived views and local actions.
    /// The host can later update instance.child without replacing other tools.
    pub(crate) fn instantiate(&self, instance: &str) -> Result<Vec<Node>, String> {
        if !identifier(instance) {
            return Err("模板实例 ID 限 1–48 位字母、数字、短横线和下划线".into());
        }
        let root = self
            .nodes
            .iter()
            .find(|n| n.parent_id.is_none())
            .ok_or("缺少模板根节点")?;
        let scoped = |id: &str| {
            if id == root.id {
                instance.to_owned()
            } else {
                format!("{instance}.{id}")
            }
        };
        let mut nodes = self.nodes.clone();
        for node in &mut nodes {
            node.id = scoped(&node.id);
            node.parent_id = node.parent_id.as_deref().map(scoped);
            if node.parent_id.is_none() {
                node.props
                    .insert("templateSource".into(), self.id.clone().into());
            }
            if let Some(binding) = node.bind() {
                let key = format!("/{instance}{binding}");
                node.props.insert("bind".into(), key.into());
            }
            if let Some(source) = node.props.get_mut("sourceId") {
                *source = scoped(source.as_str().ok_or("无效的数据源")?).into();
            }
            if let Some(ctx) = node.props.get_mut("context").and_then(Value::as_object_mut) {
                for reference in ctx.values_mut() {
                    let key = reference.as_str().and_then(path).ok_or("无效的字段引用")?;
                    *reference = format!("@path:/{instance}{key}").into();
                }
            }
            node.validate()?;
        }
        Ok(nodes)
    }
}

static BUILTINS: LazyLock<Vec<Plugin>> = LazyLock::new(|| {
    [
        include_str!("../../plugins/starter.convo.json"),
        include_str!("../../plugins/personal.convo.json"),
    ]
    .into_iter()
    .flat_map(|text| Pack::parse(text).expect("built-in plugins").templates)
    .collect()
});

/// Empty streams need no plugin allocation. A registry snapshot remains
/// immutable for the lifetime of an incoming request.
#[derive(Debug, Clone, Default)]
pub struct Registry(Option<Arc<[Plugin]>>);

impl Registry {
    pub fn all(&self) -> &[Plugin] {
        self.0.as_deref().unwrap_or_else(|| BUILTINS.as_slice())
    }

    pub fn shortcuts(&self) -> impl Iterator<Item = (&Plugin, &str)> {
        self.all()
            .iter()
            .filter_map(|item| Some((item, item.quick_label.as_deref()?)))
    }

    pub fn reload(&mut self, dirs: &[&Path]) -> usize {
        let mut templates = BUILTINS.clone();
        let mut skipped = 0;
        for directory in dirs {
            let Ok(files) = fs::read_dir(directory) else {
                continue;
            };
            let mut files: Vec<_> = files
                .flatten()
                .filter(|file| {
                    let name = file.file_name().to_string_lossy().to_ascii_lowercase();
                    name.ends_with(".convo.json") || name.ends_with(".skyview.json")
                })
                .filter(|file| file.file_type().is_ok_and(|kind| kind.is_file()))
                .map(|file| file.path())
                .collect();
            files.sort();
            for (i, file) in files.into_iter().enumerate() {
                if i >= MAX_TEMPLATES {
                    skipped += 1;
                    continue;
                }
                let Ok(pack) = Pack::read(&file) else {
                    skipped += 1;
                    continue;
                };
                let added = pack
                    .templates
                    .iter()
                    .filter(|item| !templates.iter().any(|t| t.id == item.id))
                    .count();
                if added + templates.len() > MAX_TEMPLATES {
                    skipped += 1;
                    continue;
                }
                for item in pack.templates {
                    if let Some(previous) = templates.iter_mut().find(|t| t.id == item.id) {
                        *previous = item;
                    } else {
                        templates.push(item);
                    }
                }
            }
        }
        self.0 = Some(templates.into());
        skipped
    }

    pub fn by_name(&self, query: &str) -> Option<&Plugin> {
        self.all().iter().find(|t| t.id == query).or_else(|| {
            self.all().iter().find(|t| {
                t.name == query
                    || t.quick_label.as_deref() == Some(query)
                    || t.aliases.iter().any(|a| a == query)
            })
        })
    }

    pub fn for_agent(&self, id: &str) -> Option<&Plugin> {
        self.all()
            .iter()
            .find(|item| item.agent_visible && item.id == id)
    }

    pub fn manifest(&self) -> Value {
        Value::Array(
            self.all()
                .iter()
                .filter(|t| t.agent_visible)
                .map(|t| {
                    let saves: Vec<_> = t
                        .nodes
                        .iter()
                        .filter(|n| n.text("actionId") == SAVE_LOCAL_FORM)
                        .take(4)
                        .map(|n| {
                            let columns: Vec<_> = crate::actions::form_bindings(n)
                                .take(16)
                                .map(|(name, _)| name.chars().take(48).collect::<String>())
                                .collect();
                            json!({"id":n.id, "columns":columns})
                        })
                        .collect();
                    json!({"id":t.id,"name":t.name,"saves":saves})
                })
                .collect(),
        )
    }
}
