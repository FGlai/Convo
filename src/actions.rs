//! Demo action handlers are ordinary functions producing the same wire format as an agent.
//! No incoming string is ever used to launch a program or choose an arbitrary URL.
use crate::{
    protocol::{Kind, Model, Node, pretty_value, valid_calendar_value},
    stream::Forest,
};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

pub const SAVE_LOCAL_FORM: &str = "save_local_form";

/// Keys are the user-facing labels in the confirmation. Only path references
/// can be refilled. Never infer fields from unrelated controls on the canvas.
pub(crate) fn form_bindings(node: &Node) -> impl Iterator<Item = (&str, &str)> {
    node.props
        .get("context")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(label, reference)| {
            let path = reference.as_str()?.strip_prefix("@path:")?.trim();
            Some((label.as_str(), path))
        })
}

pub fn required_bindings(forest: &Forest) -> HashSet<String> {
    forest
        .iter()
        .filter(|node| node.text("actionId") == SAVE_LOCAL_FORM)
        .flat_map(|node| {
            form_bindings(node)
                .filter(|(label, _)| node.array("required").iter().any(|key| key == *label))
                .map(|(_, path)| path.to_owned())
        })
        .collect()
}

/// Display readable labels in the data panel while keeping the stable paths
/// in the SQLite records. Disambiguate repeated copies of the same form.
pub fn display_fields(forest: &Forest, fields: &Model) -> Map<String, Value> {
    let mut labels = HashMap::new();
    for button in forest
        .iter()
        .filter(|n| n.text("actionId") == SAVE_LOCAL_FORM)
    {
        for (label, path) in form_bindings(button) {
            if !label.trim().is_empty() && !label.starts_with('/') {
                labels.entry(path).or_insert(label);
            }
        }
    }
    let mut display = Map::new();
    for (key, value) in &fields.0 {
        let label = labels.get(key.as_str()).copied().unwrap_or(key);
        let mut name = label.to_owned();
        let mut copy = 1;
        while display.contains_key(&name) {
            copy += 1;
            name = format!("{label}（{copy}）");
        }
        display.insert(name, value.clone());
    }
    display
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub request_id: u64,
    pub node_id: String,
    pub action_id: String,
    pub payload: Map<String, Value>,
    #[serde(skip)]
    pub confirm: String,
}

impl Request {
    /// Store the values the user reviewed, keyed by the original bindings for refill.
    pub fn local_form_fields(&self, node: &Node) -> Model {
        let mut fields = Model::default();
        for (key, path) in form_bindings(node) {
            if let Some(value) = self.payload.get(key) {
                fields.set(path, value.clone());
            }
        }
        fields
    }

    /// Reset only the controls named in the local contract. The SQLite
    /// acknowledgement can race edits, so compare against the confirmed values.
    pub fn reset_after_save(&self, forest: &Forest, live: &Model) -> Model {
        let mut resets = Model::default();
        let Some(button) = forest.nodes.get(&self.node_id) else {
            return resets;
        };
        if self.action_id != SAVE_LOCAL_FORM || button.array("clearAfterSave").is_empty() {
            return resets;
        }
        let keys: HashSet<_> = form_bindings(button)
            .filter(|(label, path)| {
                button
                    .array("clearAfterSave")
                    .iter()
                    .any(|item| item == label)
                    && self.payload.get(*label) == Some(live.get(path))
            })
            .map(|(_, path)| path)
            .collect();
        for field in forest
            .iter()
            .filter(|field| field.bind().is_some_and(|key| keys.contains(key.as_ref())))
        {
            resets.initialize(field);
        }
        resets
    }

    pub(crate) fn validate_local_form(&self, node: &Node, forest: &Forest) -> Result<(), String> {
        let bindings: HashMap<_, _> = form_bindings(node).map(|(key, path)| (path, key)).collect();
        if self.payload.is_empty() || bindings.len() != self.payload.len() {
            return Err("保存表单需要为每个字段指定独立的绑定路径".into());
        }
        let missing: Vec<_> = node
            .array("required")
            .iter()
            .filter_map(Value::as_str)
            .filter(|key| self.s(key).is_empty())
            .collect();
        if !missing.is_empty() {
            return Err(format!("请填写{}", missing.join("、")));
        }
        let mut present = HashSet::new();
        for field in forest
            .iter()
            .filter(|n| matches!(n.kind, Kind::Field | Kind::Toggle | Kind::List))
        {
            let Some(path) = field.bind() else { continue };
            let Some(&label) = bindings.get(path.as_ref()) else {
                continue;
            };
            if !forest.attached(&field.id) {
                return Err(format!("请等待「{label}」加载完成"));
            }
            present.insert(label);
            let value = &self.payload[label];
            if value.is_null() || value == "" {
                continue;
            }
            match field.text("inputType") {
                "number" => {
                    let number = self
                        .num(label)
                        .ok_or_else(|| format!("「{label}」请填写有效数字"))?;
                    if let Some(min) = field.number("min")
                        && number < min
                    {
                        return Err(format!("「{label}」不能小于 {min}"));
                    }
                    if let Some(max) = field.number("max")
                        && number > max
                    {
                        return Err(format!("「{label}」不能大于 {max}"));
                    }
                    if field.props.get("integer").and_then(Value::as_bool) == Some(true)
                        && number.fract() != 0.
                    {
                        return Err(format!("「{label}」请填写整数"));
                    }
                }
                kind @ ("date" | "datetime") if !valid_calendar_value(kind, &self.s(label)) => {
                    return Err(format!("「{label}」请选择有效日期"));
                }
                // Presets constrain menu choices, not values retained from an
                // earlier editor, a shared text field or a restored record.
                "select" if value.is_object() || value.is_array() => {
                    return Err(format!("请重新选择「{label}」"));
                }
                _ => {}
            }
        }
        if present.len() != self.payload.len() {
            return Err("部分表单字段已移除或未绑定，无法保存".into());
        }
        Ok(())
    }

    pub fn resolve(number: u64, node: &Node, model: &Model) -> Option<Self> {
        let action = node.text("actionId");
        if action.is_empty()
            || !matches!(
                node.kind,
                crate::protocol::Kind::Button | crate::protocol::Kind::Text
            )
        {
            return None;
        }
        let confirm = match node.props.get("confirm") {
            Some(Value::String(s)) if !s.trim().is_empty() => s.clone(),
            Some(Value::Bool(true)) => "确认执行此操作？".into(),
            _ if matches!(
                action,
                "createSubscription" | "submitTrip" | "assign" | "followUp"
            ) =>
            {
                "确认提交信息？".into()
            }
            _ => String::new(),
        };
        Some(Self {
            request_id: number,
            node_id: node.id.clone(),
            action_id: action.into(),
            payload: model.resolve(node),
            confirm,
        })
    }
    fn s(&self, key: &str) -> String {
        self.payload
            .get(key)
            .map(pretty_value)
            .unwrap_or_default()
            .trim()
            .to_owned()
    }
    fn num(&self, key: &str) -> Option<f64> {
        self.s(key).parse::<f64>().ok().filter(|x| x.is_finite())
    }
}

#[derive(Default, Debug)]
pub struct Response {
    pub lines: String,
    pub message: String,
    pub ok: bool,
    /// Committed after the last node, never for an interrupted response.
    pub changes: Map<String, Value>,
}

fn node(id: &str, parent: Option<&str>, kind: &str, props: Value) -> Value {
    json!({"id":id,"parentId":parent,"type":kind,"props":props})
}
fn root(id: &str, kind: &str, props: Value) -> Value {
    node(id, None, kind, props)
}
fn alert(id: &str, tone: &str, message: &str) -> Value {
    root(id, "alert", json!({"tone":tone,"message":message}))
}
fn response(nodes: Vec<Value>, message: &str, ok: bool) -> Response {
    let mut lines = String::new();
    for item in nodes {
        lines.push_str(&item.to_string());
        lines.push('\n');
    }
    Response {
        lines,
        message: message.to_owned(),
        ok,
        ..Default::default()
    }
}
fn fail(message: &str) -> Response {
    response(vec![alert("result", "danger", message)], message, false)
}
fn success(message: &str) -> Response {
    response(vec![alert("result", "success", message)], message, true)
}

pub fn mock(req: &Request, forest: &Forest) -> Response {
    let s = |k: &str| req.s(k);
    match req.action_id.as_str() {
        "createSubscription" => {
            let email = s("email");
            let valid_email = email.split_once('@').is_some_and(|(local, host)| {
                !local.is_empty()
                    && !host.contains('@')
                    && host.split('.').count() >= 2
                    && host.split('.').all(|x| !x.is_empty())
                    && !email.chars().any(char::is_whitespace)
            });
            if !valid_email {
                return fail("邮箱格式有误，请填写有效的账单邮箱。");
            }
            let Some(seats) = req
                .num("seats")
                .filter(|n| (1.0..=500.).contains(n) && n.fract() == 0.)
            else {
                return fail("席位数量需要是 1 至 500 的整数。");
            };
            let plan = s("plan");
            let price = match plan.as_str() {
                "基础版" => 29,
                "专业版" => 79,
                "企业版" => 169,
                _ => return fail("请选择订阅套餐。"),
            };
            let amount = seats as u32 * price;
            response(
                vec![
                    alert(
                        "result",
                        "success",
                        &format!("已为 {email} 创建 {plan} 订阅，{seats} 个席位，每月 ¥{amount}。"),
                    ),
                    root(
                        "invoice",
                        "field",
                        json!({"label":"发票抬头","bind":"/invoice","inputType":"input","placeholder":"可选，填写后保存开票信息"}),
                    ),
                    root(
                        "billing",
                        "button",
                        json!({"label":"保存开票信息","actionId":"invoice","context":{"title":"@path:/invoice"},"variant":"secondary"}),
                    ),
                ],
                "订阅成功，已返回开票表单",
                true,
            )
        }
        "invoice" => {
            if s("title").is_empty() {
                fail("请先填写发票抬头。")
            } else {
                response(
                    vec![alert(
                        "invoice-result",
                        "success",
                        &format!("已保存开票信息 · {}", s("title")),
                    )],
                    "开票信息已保存",
                    true,
                )
            }
        }
        "summary" | "generateSummary" => {
            let region = s("region");
            let region = if region.is_empty() {
                "全部区域"
            } else {
                &region
            };
            let note = s("memo");
            let focus = match region {
                "华南区" => "企业客户的续约贡献最高，建议优先跟进未来 30 天到期的客户。",
                "华东区" => "渠道分销增长较快，建议对重点经销商补充库存。",
                "华北区" => "订单转化低于平均水平，建议检查新客试用到付费的转化环节。",
                _ => "12 月营收 28.2 万元，环比增长 25.9%。直营电商是最主要的收入来源。",
            };
            let note = if note.is_empty() {
                String::new()
            } else {
                format!(" 关注事项：{note}")
            };
            response(
                vec![
                    root(
                        "brief",
                        "card",
                        json!({"title":format!("{region} · 营收简报"),"tag":"已生成"}),
                    ),
                    node(
                        "finding",
                        Some("brief"),
                        "text",
                        json!({"text":format!("{focus}{note}")}),
                    ),
                    node(
                        "next-step",
                        Some("brief"),
                        "alert",
                        json!({"tone":"info","message":"建议本周核对重点客户名单，跟踪年末回款进度。"}),
                    ),
                ],
                "营收简报已生成",
                true,
            )
        }
        "followUp" | "submitFollowUp" => {
            let msg = format!(
                "已安排{} · {} · {}优先级",
                s("name"),
                s("method"),
                s("priority")
            );
            response(
                vec![
                    alert("result", "success", &msg),
                    root(
                        "reminder",
                        "field",
                        json!({"label":"提醒时间","bind":"/reminder","inputType":"select","options":["明天上午","明天下午","下周一"]}),
                    ),
                    root(
                        "save-reminder",
                        "button",
                        json!({"label":"设置提醒","actionId":"remind","context":{"when":"@path:/reminder"}}),
                    ),
                ],
                "跟进计划已创建",
                true,
            )
        }
        "remind" => success(&format!("提醒已设为{}（模拟）。", s("when"))),
        "addTask" | "saveTasks" => {
            let mut items = req
                .payload
                .get("tasks")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if req.action_id == "addTask" {
                let text = s("text");
                if text.is_empty() {
                    return fail("请填写新任务。");
                }
                if items.len() >= 100 || text.chars().count() > 120 {
                    return fail("最多添加 100 项任务，每项不超过 120 字。");
                }
                items.push(json!({"text":text,"done":false}));
            }
            let done = items.iter().filter(|i| i["done"] == true).count();
            let progress = (done as f64 * 100.0 / items.len().max(1) as f64).round();
            let msg = format!("已同步 {done} / {} 项进度", items.len());
            let mut reply = response(
                vec![
                    node(
                        "progress",
                        Some("tasks"),
                        "progress",
                        json!({"value":progress,"label":"当前进度"}),
                    ),
                    node(
                        "list",
                        Some("tasks"),
                        "list",
                        json!({"items":items,"bind":"/tasks"}),
                    ),
                    alert("result", "success", &msg),
                ],
                &msg,
                true,
            );
            reply.changes.insert("/tasks".into(), Value::Array(items));
            if req.action_id == "addTask" {
                reply.changes.insert("/newTask".into(), json!(""));
            }
            reply
        }
        "sample" => sample(forest, req.request_id),
        "threshold" => {
            let Some(limit) = req.num("limit").filter(|x| *x > 0.) else {
                return fail("延迟上限应大于零。");
            };
            let current = match s("service").as_str() {
                "商品检索" => 91.0,
                "支付网关" => 216.0,
                _ => forest
                    .nodes
                    .get("samples")
                    .and_then(|n| n.array("data").last())
                    .and_then(|v| v["value"].as_f64())
                    .unwrap_or(182.),
            };
            let msg = format!("{} · 当前 {current} ms，上限 {limit} ms。", s("service"));
            if current > limit {
                fail(&format!("超出阈值 · {msg}"))
            } else {
                success(&format!("运行正常 · {msg}"))
            }
        }
        "estimate" => {
            let valid = |x: &f64| x.fract() == 0. && (1.0..=100.0).contains(x);
            let (Some(days), Some(people), Some(rail)) = (
                req.num("days").filter(valid),
                req.num("people").filter(valid),
                req.num("rail").filter(|x| (0.0..=1_000_000.).contains(x)),
            ) else {
                return fail("人数和天数需为 1 至 100 的整数，交通费需为有效的非负金额。");
            };
            let daily = match s("city").as_str() {
                "上海" => 650.,
                "深圳" => 600.,
                "杭州" => 530.,
                _ => 450.,
            };
            let total = daily * days * people + rail;
            response(
                vec![
                    alert(
                        "result",
                        "info",
                        &format!(
                            "{} · 每人每天 ¥{daily} × {days} 天 × {people} 人，另加交通 ¥{rail}，合计 ¥{total:.2}。",
                            s("city")
                        ),
                    ),
                    root(
                        "approver",
                        "field",
                        json!({"label":"审批人","inputType":"select","bind":"/approver","options":["部门负责人","财务负责人"]}),
                    ),
                    root(
                        "send",
                        "button",
                        json!({"label":"提交审批","confirm":"确认按试算结果提交审批？","actionId":"submitTrip",
                    "context":{"city":s("city"),"total":format!("{total:.2}"),"approver":"@path:/approver","reason":s("reason")}}),
                    ),
                ],
                "已生成预算与审批表单",
                true,
            )
        }
        "submitTrip" => success(&format!(
            "已向{}提交{}行程审批，预算 ¥{}。",
            s("approver"),
            s("city"),
            s("total")
        )),
        "assign" => {
            if s("brief").is_empty() {
                return fail("请填写工作内容。");
            }
            let tag = if req.payload.get("urgent") == Some(&Value::Bool(true)) {
                "紧急"
            } else {
                "待跟进"
            };
            let id = format!("assignment-{}", req.request_id);
            response(
                vec![
                    root(
                        &id,
                        "card",
                        json!({"title":format!("{} 的行动项",s("owner")),"tag":tag}),
                    ),
                    node(
                        &format!("{id}-text"),
                        Some(&id),
                        "text",
                        json!({"text":s("brief")}),
                    ),
                ],
                "行动项已创建",
                true,
            )
        }
        // The component gallery can exercise arbitrary, explicitly declared data paths.
        "echo" => {
            let items: Vec<_> = req
                .payload
                .iter()
                .map(|(k, v)| json!({"k":k,"v":pretty_value(v)}))
                .collect();
            let mut nodes = vec![alert("result", "success", "模拟接口已收到提交数据。")];
            if !items.is_empty() {
                nodes.push(root("echo-data", "kv", json!({"items":items})))
            }
            response(nodes, "数据已提交", true)
        }
        _ => fail(&format!(
            "本地模拟未注册动作「{}」。可使用 echo 回显数据。",
            req.action_id
        )),
    }
}

/// Build an in-place update for a single sensor interval.
pub fn sample(forest: &Forest, t: u64) -> Response {
    let v = 140 + (t % 104 * 37) % 104;
    let mut points = forest
        .nodes
        .get("samples")
        .map(|n| n.array("data").to_owned())
        .unwrap_or_default();
    if points.len() >= 7 {
        points.remove(0);
    }
    let mins = (630 + 5 * (t % 288)) % 1440;
    points.push(json!({"label":format!("{:02}:{:02}",mins/60,mins%60),"value":v}));
    response(
        vec![
            node(
                "p95",
                Some("metrics"),
                "metric",
                json!({"label":"P95 延迟","value":format!("{v} ms"),"delta":if v>200 {"偏高"}else{"正常"},"tone":if v>200 {"warn"}else{"up"},"spark":[142,176,133,219,161,206,v]}),
            ),
            node(
                "rps",
                Some("metrics"),
                "metric",
                json!({"label":"每秒请求","value":2150+(t%500*113)%500,"delta":"实时","tone":"info","spark":[10,14,11,18,13,21,19,17+t%10]}),
            ),
            node(
                "samples",
                Some("latency"),
                "chart",
                json!({"legend":"P95","unit":"ms","data":points}),
            ),
        ],
        "已接收一组新采样",
        true,
    )
}
