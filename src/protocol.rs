use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::borrow::Cow;

/// A saved-row view can display every column accepted by a form action.
pub const MAX_FORM_COLUMNS: usize = 100;

/// The type whitelist. Deserialization rejects arbitrary types before the view sees them.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Card,
    Row,
    Divider,
    Metric,
    Chart,
    Text,
    Table,
    List,
    Kv,
    Progress,
    Badge,
    Avatar,
    Alert,
    Quote,
    Timeline,
    #[serde(alias = "input")]
    Field,
    Toggle,
    Button,
    Tooltip,
    Error,
}

impl Kind {
    pub fn is_container(self) -> bool {
        matches!(self, Kind::Card | Kind::Row)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    pub id: String,
    pub parent_id: Option<String>,
    #[serde(rename = "type")]
    pub kind: Kind,
    pub props: Map<String, Value>,
}

pub fn valid_id(id: &str) -> bool {
    !id.trim().is_empty()
        && id.len() <= 128
        && !id.starts_with('~')
        && !id.chars().any(char::is_control)
}

/// Bindings are keys, never object traversal. "/a/b" and "/a" are unrelated values.
pub fn path(input: &str) -> Option<Cow<'_, str>> {
    let input = input.trim();
    let legacy = input.strip_prefix("@command:").map(str::trim);
    let s = match legacy {
        Some(name) if !name.starts_with('/') => Cow::Owned(format!("/{name}")),
        Some(path) => Cow::Borrowed(path),
        None => Cow::Borrowed(input.strip_prefix("@path:").unwrap_or(input).trim()),
    };
    (s.starts_with('/')
        && s.len() <= 256
        && s[1..].split('/').all(|k| {
            !matches!(
                k,
                "" | "." | ".." | "__proto__" | "constructor" | "prototype"
            ) && !k.chars().any(char::is_control)
        }))
    .then_some(s)
}

pub fn pretty_value(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        Value::Bool(true) => "是".into(),
        Value::Bool(false) => "否".into(),
        other => other.to_string(),
    }
}

/// Both native and web calendar controls store local wall time to the minute.
pub fn valid_calendar_value(input_type: &str, value: &str) -> bool {
    match input_type {
        "date" => value.len() == 10 && jiff::civil::Date::strptime("%Y-%m-%d", value).is_ok(),
        "datetime" => {
            value.len() == 16 && jiff::civil::DateTime::strptime("%Y-%m-%d %H:%M", value).is_ok()
        }
        _ => false,
    }
}

impl Node {
    pub fn parse(line: &str) -> Result<Self, String> {
        let raw: Value = serde_json::from_str(line)
            .map_err(|e| format!("JSON 格式错误 · 第 {} 列", e.column()))?;
        Self::from_value(&raw)
    }

    pub(crate) fn from_value(raw: &Value) -> Result<Self, String> {
        if !raw.is_object() {
            return Err("每一行必须是一个节点对象".into());
        }
        let parsed = Self::deserialize(raw).map_err(|e| {
            let msg = e.to_string();
            if msg.contains("unknown variant") {
                format!(
                    "未注册的组件「{}」",
                    raw["type"]
                        .as_str()
                        .unwrap_or("?")
                        .chars()
                        .take(64)
                        .collect::<String>()
                )
            } else {
                format!(
                    "节点结构无效 · {}",
                    msg.chars().take(140).collect::<String>()
                )
            }
        })?;
        parsed.validate()?;
        Ok(parsed)
    }

    pub fn error(number: u64, message: &str) -> Self {
        Self {
            id: format!("~error-{number}"),
            parent_id: None,
            kind: Kind::Error,
            props: Map::from_iter([("message".into(), json!(message))]),
        }
    }

    pub fn text(&self, key: &str) -> &str {
        self.props
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
    }
    pub fn label(&self, key: &str) -> String {
        self.props.get(key).map(pretty_value).unwrap_or_default()
    }
    pub fn array(&self, key: &str) -> &[Value] {
        self.props
            .get(key)
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }
    pub fn number(&self, key: &str) -> Option<f64> {
        self.props.get(key).and_then(Value::as_f64)
    }
    pub fn bind(&self) -> Option<Cow<'_, str>> {
        path(self.text("bind"))
    }

    /// Storage and validation contract, independent of the editor widget.
    pub(crate) fn binding_kind(&self) -> &str {
        match self.kind {
            Kind::List => "list",
            Kind::Toggle => "toggle",
            Kind::Field => match self.text("inputType") {
                "" | "text" | "input" | "textarea" | "select" => "text",
                other => other,
            },
            _ => "",
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if !valid_id(&self.id) || self.parent_id.as_ref().is_some_and(|s| !valid_id(s)) {
            return Err("id 或 parentId 无效".into());
        }
        if self.parent_id.as_ref() == Some(&self.id) {
            return Err("节点不能引用自身".into());
        }
        let fail = |s: &str| Err(format!("{} · {s}", self.id));
        let required = |k: &str| {
            if self.text(k).trim().is_empty() {
                fail(&format!("缺少文本属性 {k}"))
            } else {
                Ok(())
            }
        };
        let items = self.array("items");
        let valid_array = |k: &str, max: usize| {
            self.props
                .get(k)
                .and_then(Value::as_array)
                .is_some_and(|a| a.len() <= max)
        };
        let props = &self.props;
        if props.contains_key("bind")
            && !matches!(self.kind, Kind::Field | Kind::Toggle | Kind::List)
        {
            return fail("只有输入控件、开关和清单可以绑定数据");
        }
        if props.contains_key("actionId") && !matches!(self.kind, Kind::Text | Kind::Button) {
            return fail("动作需要按钮或带操作的标题");
        }
        if props.contains_key("autoFill")
            && (self.kind != Kind::Field
                || props.contains_key("value")
                || !matches!(
                    (self.text("inputType"), self.text("autoFill")),
                    ("date", "today") | ("datetime", "now")
                ))
        {
            return fail("autoFill 仅支持日期 today 或日期时间 now，不能同时指定 value");
        }
        if self.text("actionId") == crate::actions::SAVE_LOCAL_FORM {
            let Some(ctx) = props.get("context").and_then(Value::as_object) else {
                return fail("本机保存需要 context 引用字段");
            };
            let bindings: std::collections::HashSet<_> = crate::actions::form_bindings(self)
                .map(|(_, p)| p)
                .collect();
            let invalid_labels = |name: &str| {
                props.get(name).is_some_and(|v| {
                    v.as_array().is_none_or(|keys| {
                        keys.iter()
                            .any(|k| k.as_str().is_none_or(|label| !ctx.contains_key(label)))
                    })
                })
            };
            if self.kind != Kind::Button
                || ctx.is_empty()
                || bindings.len() != ctx.len()
                || ctx
                    .keys()
                    .any(|key| key.trim().is_empty() || key.trim() != key)
                || invalid_labels("required")
            {
                return fail("本机保存需使用独立的 @path: 字段，必填项引用 context 列名");
            }
            if invalid_labels("clearAfterSave") {
                return fail("clearAfterSave 需要指定 context 中的列名");
            }
        } else if props.contains_key("clearAfterSave") {
            return fail("clearAfterSave 只适用于本机保存");
        }
        let scalar = |v: &Value| !(v.is_object() || v.is_array());
        let chart_value = |v: &Value| v.as_f64().is_some_and(|x| x.abs() <= 1e12);
        let derived = props.contains_key("sourceId");
        if derived
            && (!valid_id(self.text("sourceId"))
                || self.text("sourceId") == self.id
                || !matches!(self.kind, Kind::Chart | Kind::Metric | Kind::Table))
        {
            return fail("sourceId 需要引用另一张表格或保存按钮");
        }
        if derived
            && props
                .get("limit")
                .is_some_and(|n| !matches!(n.as_u64(), Some(1..=120)))
        {
            return fail("显示条数需要 1–120 的整数");
        }
        if derived && props.contains_key("context") {
            return fail("数据视图只能使用 sourceId 或 context 中的一种");
        }
        if props.contains_key("scope")
            && (!derived || !matches!(self.text("scope"), "recent" | "thisMonth" | "all"))
        {
            return fail("scope 需要本机数据源，支持 recent、thisMonth 或 all");
        }
        let archive = matches!(self.text("scope"), "thisMonth" | "all");
        if self.text("scope") == "thisMonth" {
            required("dateColumn")?;
        } else if props.contains_key("dateColumn") {
            return fail("dateColumn 仅适用于 thisMonth");
        }
        if archive && !(self.kind == Kind::Metric || self.kind == Kind::Chart) {
            return fail("跨期汇总仅支持指标和趋势图");
        }
        if archive && self.kind == Kind::Metric && props.contains_key("limit") {
            return fail("跨期指标不能同时限制明细行数");
        }
        if props.contains_key("chartStyle")
            && (self.kind != Kind::Chart || !matches!(self.text("chartStyle"), "line" | "bar"))
        {
            return fail("chartStyle 仅用于图表，支持 line 或 bar");
        }
        if archive && self.kind == Kind::Chart {
            if !matches!(self.text("bucket"), "day" | "month" | "category")
                || !crate::analysis::AGGREGATES.contains(&self.text("aggregate"))
            {
                return fail("分组图表需要 bucket 为 day、month 或 category，并指定 aggregate");
            }
        } else if props.contains_key("bucket")
            || (self.kind == Kind::Chart && props.contains_key("aggregate"))
        {
            return fail("分组趋势需要 scope 为 all 或 thisMonth");
        }
        // Optional display fields are used by the inspector and the component
        // editor as well as the node itself. Validate them before any view sees
        // the record, regardless of whether this particular layout uses them.
        for key in [
            "title",
            "subtitle",
            "text",
            "label",
            "message",
            "actionLabel",
            "actionId",
            "placeholder",
            "variant",
            "tone",
            "author",
            "tag",
            "unit",
            "compare",
            "legend",
            "tooltip",
        ] {
            if props.get(key).is_some_and(|v| !v.is_string()) {
                return fail(&format!("{key} 必须是文本"));
            }
        }
        let require_binding = || {
            if self.bind().is_some() {
                Ok(())
            } else {
                fail("bind 需要有效的 /路径")
            }
        };
        if props
            .get("confirm")
            .is_some_and(|v| !v.is_boolean() && !v.is_string())
        {
            return fail("confirm 需要布尔值或文本");
        }
        if !self.text("actionLabel").is_empty() {
            required("actionId")?;
        }
        if let Some(context) = props.get("context") {
            let Some(ctx) = context.as_object() else {
                return fail("context 需要对象");
            };
            if ctx.len() > MAX_FORM_COLUMNS {
                return fail(&format!("一次动作最多 {MAX_FORM_COLUMNS} 个参数"));
            }
            if ctx
                .values()
                .filter_map(Value::as_str)
                .any(|s| s.starts_with("@path:") && path(s).is_none())
            {
                return fail("无效的 @path: 引用");
            }
        }
        match self.kind {
            Kind::Card | Kind::Divider => (),
            Kind::Row => {
                if props
                    .get("cols")
                    .is_some_and(|v| !matches!(v.as_u64(), Some(1..=4)))
                {
                    return fail("分栏数应为 1 到 4");
                }
            }
            Kind::Chart if derived => {
                required("x")?;
                required("y")?;
                if props.contains_key("data") {
                    return fail("请只选择 sourceId 或 data 作为图表数据");
                }
            }
            Kind::Chart => {
                if !valid_array("data", 120)
                    || self.array("data").is_empty()
                    || self.array("data").iter().any(|v| {
                        !v["label"].is_string()
                            || !chart_value(&v["value"])
                            || (!v["previous"].is_null() && !chart_value(&v["previous"]))
                    })
                {
                    return fail("图表需要 1 至 120 个 {label, value} 数据点");
                }
            }
            Kind::Metric => {
                required("label")?;
                if derived || props.contains_key("aggregate") {
                    if !crate::analysis::AGGREGATES.contains(&self.text("aggregate")) {
                        return fail("聚合操作支持 sum、average、min、max、count");
                    }
                    if derived
                        && (self.text("aggregate") != "count" || props.contains_key("column"))
                    {
                        required("column")?;
                    }
                    if !derived
                        && props
                            .get("context")
                            .and_then(Value::as_object)
                            .is_none_or(Map::is_empty)
                    {
                        return fail("聚合指标需要 sourceId 或字段 context");
                    }
                    if props
                        .get("precision")
                        .is_some_and(|n| !matches!(n.as_u64(), Some(0..=8)))
                    {
                        return fail("小数位数需要 0–8 的整数");
                    }
                } else if !props
                    .get("value")
                    .is_some_and(|v| v.is_string() || v.is_number())
                {
                    return fail("指标缺少 value");
                }
                if props.contains_key("spark")
                    && (!valid_array("spark", 120)
                        || self.array("spark").iter().any(|v| !chart_value(v)))
                {
                    return fail("spark 需要数字数组");
                }
            }
            Kind::Table => {
                let cols = self.array("columns");
                if !(1..=MAX_FORM_COLUMNS).contains(&cols.len())
                    || !cols.iter().all(Value::is_string)
                {
                    return fail(&format!(
                        "columns 需要 1 至 {MAX_FORM_COLUMNS} 个文本列名，当前 {} 列",
                        cols.len()
                    ));
                }
                if derived {
                    // Some providers emit an empty placeholder for a local view.
                    if props.contains_key("rows") && !valid_array("rows", 0) {
                        return fail("引用 sourceId 的表格由本机提供数据，请移除 rows");
                    }
                } else if !valid_array("rows", 200) {
                    return fail(
                        "静态表格需要 rows 数组，最多 200 行。读取本机记录请指定 sourceId",
                    );
                }
                for (i, row) in self.array("rows").iter().enumerate() {
                    let Some(cells) = row.as_array() else {
                        return fail(&format!("第 {} 行需要单元格数组", i + 1));
                    };
                    if cells.len() != cols.len() {
                        return fail(&format!(
                            "第 {} 行有 {} 个单元格，需要与 {} 列表头一致",
                            i + 1,
                            cells.len(),
                            cols.len()
                        ));
                    }
                    if !cells.iter().all(scalar) {
                        return fail(&format!("第 {} 行只支持文本、数字、布尔值或 null", i + 1));
                    }
                }
            }
            Kind::List => {
                if !valid_array("items", 200)
                    || !items.iter().all(|v| {
                        v.is_string()
                            || (v["text"].is_string()
                                && (v["done"].is_null() || v["done"].is_boolean()))
                    })
                {
                    return fail("列表需要文本或 {text, done} 数组");
                }
                if props.contains_key("bind") {
                    require_binding()?;
                }
            }
            Kind::Kv => {
                if !valid_array("items", 100)
                    || !items
                        .iter()
                        .all(|i| i["k"].is_string() && i.get("v").is_some_and(scalar))
                {
                    return fail("需要 {k, v} 数组");
                }
            }
            Kind::Timeline => {
                if !valid_array("items", 100)
                    || !items.iter().all(|i| {
                        i["title"].is_string()
                            && i.get("time").is_none_or(Value::is_string)
                            && i.get("desc").is_none_or(Value::is_string)
                    })
                {
                    return fail("时间线需要文本 title，time 和 desc 可选");
                }
            }
            Kind::Field | Kind::Toggle => {
                required("label")?;
                require_binding()?;
                if self.kind == Kind::Field {
                    if props.get("value").is_some_and(|v| !scalar(v))
                        || props
                            .get("inputType")
                            .is_some_and(|v| v.as_str().is_none_or(str::is_empty))
                    {
                        return fail("输入类型和默认值需要有效标量");
                    }
                    if props.contains_key("options")
                        && (self.array("options").is_empty()
                            || !valid_array("options", 80)
                            || !self.array("options").iter().all(Value::is_string))
                    {
                        return fail("options 需要 1 至 80 个文本选项");
                    }
                    match self.text("inputType") {
                        "" | "text" | "input" | "textarea" => (),
                        "number" => {
                            if props.get("min").is_some_and(|v| !v.is_number())
                                || props.get("max").is_some_and(|v| !v.is_number())
                                || self
                                    .number("min")
                                    .zip(self.number("max"))
                                    .is_some_and(|(min, max)| min > max)
                                || props.get("integer").is_some_and(|v| !v.is_boolean())
                            {
                                return fail("数字框需要有效的 min、max 范围及布尔值 integer");
                            }
                        }
                        kind @ ("date" | "datetime") => {
                            if props.get("value").is_some_and(|v| {
                                !v.is_null()
                                    && v != ""
                                    && !valid_calendar_value(kind, self.text("value"))
                            }) {
                                return fail(
                                    "日期格式为 YYYY-MM-DD，日期时间格式为 YYYY-MM-DD HH:mm",
                                );
                            }
                        }
                        "select" => {
                            if self.array("options").is_empty()
                                || props
                                    .get("value")
                                    .is_some_and(|v| !self.array("options").contains(v))
                            {
                                return fail("请提供有效的 options 字符串数组与默认值");
                            }
                        }
                        _ => return fail("未知的输入类型"),
                    }
                } else if props.get("value").is_some_and(|v| !v.is_boolean()) {
                    return fail("开关默认值需要布尔值");
                }
            }
            Kind::Button => {
                required("label")?;
                required("actionId")?;
            }
            Kind::Progress if props.contains_key("aggregate") => {
                if self.text("aggregate") != "completion"
                    || props
                        .get("context")
                        .and_then(Value::as_object)
                        .is_none_or(|ctx| {
                            ctx.is_empty()
                                || ctx
                                    .values()
                                    .any(|v| !v.as_str().is_some_and(|s| s.starts_with("@path:")))
                        })
                {
                    return fail("动态进度需要 completion 和指向开关的 context");
                }
                if props.contains_key("value")
                    && !self
                        .number("value")
                        .is_some_and(|v| (0.0..=100.0).contains(&v))
                {
                    return fail("进度应为 0 到 100 之间的数字");
                }
            }
            Kind::Progress => {
                if !self
                    .number("value")
                    .is_some_and(|v| (0.0..=100.0).contains(&v))
                {
                    return fail("进度应为 0 到 100 之间的数字");
                }
            }
            Kind::Avatar => required("name")?,
            Kind::Alert | Kind::Error => required("message")?,
            Kind::Quote | Kind::Badge | Kind::Tooltip | Kind::Text => required("text")?,
        }
        Ok(())
    }
}

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Model(pub Map<String, Value>);

impl Model {
    pub fn progress(&self, node: &Node) -> f64 {
        if node.text("aggregate") == "completion" {
            let fields = self.resolve(node);
            if !fields.is_empty() {
                let done = fields.values().filter(|value| **value == true).count();
                return (100. * done as f64 / fields.len() as f64).round();
            }
        }
        node.number("value").unwrap_or_default()
    }

    pub fn get(&self, key: &str) -> &Value {
        path(key)
            .and_then(|k| self.0.get(k.as_ref()))
            .unwrap_or(&Value::Null)
    }
    pub fn set(&mut self, key: &str, value: Value) {
        if let Some(key) = path(key) {
            self.0.insert(key.into_owned(), value);
        }
    }
    pub fn resolve(&self, node: &Node) -> Map<String, Value> {
        node.props
            .get("context")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .map(|(k, v)| {
                let value = match v.as_str() {
                    Some(s) if s.starts_with("@path:") => self.get(s).clone(),
                    _ => v.clone(),
                };
                (k.clone(), value)
            })
            .collect()
    }

    /// A selector can supply a default for a previously blank text field.
    /// Never merge a local draft into the definition or its exported options.
    pub fn initialize(&mut self, node: &Node) {
        let Some(key) = node.bind() else { return };
        if let Some(current) = self.0.get(key.as_ref())
            && !(node.text("inputType") == "select" && (current.is_null() || current == ""))
        {
            return;
        }
        let value = match node.kind {
            Kind::List => Value::Array(
                node.array("items")
                    .iter()
                    .map(|v| {
                        if v.is_string() {
                            json!({"text":v,"done":false})
                        } else {
                            v.clone()
                        }
                    })
                    .collect(),
            ),
            Kind::Toggle => json!(
                node.props
                    .get("value")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
            ),
            Kind::Field if node.text("autoFill") == "today" => {
                json!(jiff::ZonedDateTime::now().date().to_string())
            }
            Kind::Field if node.text("autoFill") == "now" => {
                json!(
                    jiff::ZonedDateTime::now()
                        .strftime("%Y-%m-%d %H:%M")
                        .to_string()
                )
            }
            Kind::Field => node
                .props
                .get("value")
                .cloned()
                .or_else(|| node.array("options").first().cloned())
                .unwrap_or(json!("")),
            _ => return,
        };
        self.set(&key, value);
    }
}
