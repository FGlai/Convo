use super::*;
use convo::stream::Stream;
use std::collections::VecDeque;

const ASSISTANT: u32 = 0x68d7bf;
const USER: u32 = 0x95b7ff;
const TURN_CHARS: usize = 16_000;

fn excerpt(value: &str, limit: usize) -> String {
    let value = value.trim();
    match value.char_indices().nth(limit) {
        Some((end, _)) => format!("{}…", &value[..end]),
        None => value.to_owned(),
    }
}

struct Entry {
    title: String,
    label: String,
    color: u32,
    metrics: Vec<(String, String)>,
}

#[derive(Default)]
struct TurnSummary {
    label: String,
    metrics: Vec<(String, String)>,
    warning: String,
}

impl TurnSummary {
    /// Summarise only the latest definitions in this response. Reading the
    /// model here would put private edits into the transcript and clipboard.
    fn from_stream(stream: &Stream) -> Self {
        let mut summary = Self::default();
        let mut parts = Vec::new();
        let (mut fields, mut views, mut actions) = (0, 0, 0);
        let mut details = Vec::new();
        let mut field_labels = Vec::new();
        let mut remaining = TURN_CHARS;
        let mut detail = |text: &str| {
            if !text.trim().is_empty() && remaining > 0 {
                let line = excerpt(text, remaining);
                remaining = remaining.saturating_sub(line.chars().count() + 1);
                details.push(line);
            }
        };
        for node in stream.turn_nodes() {
            if !matches!(node.kind, Kind::Field | Kind::Toggle | Kind::Row)
                && !field_labels.is_empty()
            {
                detail(&field_labels.join("、"));
                field_labels.clear();
            }
            match node.kind {
                Kind::Card => {
                    if parts.is_empty() && !node.text("title").is_empty() {
                        parts.push(excerpt(node.text("title"), 60));
                    } else {
                        detail(node.text("title"));
                    }
                    detail(node.text("subtitle"));
                }
                Kind::Row => (),
                Kind::Divider => detail(node.text("label")),
                Kind::Tooltip | Kind::Badge => detail(node.text("text")),
                Kind::Avatar => detail(node.text("name")),
                Kind::Field | Kind::Toggle => {
                    fields += 1;
                    let label = excerpt(node.text("label"), 60);
                    field_labels.push(if node.text("inputType") == "select" {
                        format!("{label}（下拉）")
                    } else {
                        label
                    });
                }
                Kind::Button => {
                    actions += 1;
                    detail(node.text("label"));
                }
                Kind::Error => summary.warning = excerpt(node.text("message"), 220),
                Kind::Text | Kind::Quote | Kind::Alert => {
                    let text = if node.kind == Kind::Alert {
                        node.text("message")
                    } else {
                        node.text("text")
                    };
                    detail(text);
                }
                Kind::Table => {
                    views += 1;
                    let names = node
                        .array("columns")
                        .iter()
                        .filter_map(Value::as_str)
                        .map(|name| excerpt(name, 48))
                        .collect::<Vec<_>>();
                    detail(&format!("表格 · {} 列 · {}", names.len(), names.join("、")));
                }
                Kind::Chart => {
                    views += 1;
                    let name = [node.text("legend"), node.text("title"), node.text("y")]
                        .into_iter()
                        .find(|s| !s.is_empty())
                        .unwrap_or("图表");
                    detail(name);
                }
                Kind::Metric | Kind::Progress => {
                    views += 1;
                    if summary.metrics.len() < 3
                        && node.text("aggregate").is_empty()
                        && node.text("sourceId").is_empty()
                    {
                        let (label, value) = if node.kind == Kind::Progress {
                            let label = node.text("label");
                            (
                                if label.is_empty() { "进度" } else { label },
                                format!("{}%", node.label("value")),
                            )
                        } else {
                            (node.text("label"), node.label("value"))
                        };
                        if !value.trim().is_empty() {
                            summary
                                .metrics
                                .push((excerpt(label, 40), excerpt(&value, 48)));
                        }
                    }
                }
                Kind::List | Kind::Timeline | Kind::Kv => {
                    views += 1;
                    for item in node.array("items") {
                        match node.kind {
                            Kind::Timeline => detail(&format!(
                                "{}　{}　{}",
                                pretty_value(&item["time"]),
                                pretty_value(&item["title"]),
                                pretty_value(&item["desc"])
                            )),
                            Kind::Kv => detail(&format!(
                                "{}　{}",
                                pretty_value(&item["k"]),
                                pretty_value(&item["v"])
                            )),
                            _ => detail(
                                item.as_str()
                                    .or_else(|| item["text"].as_str())
                                    .unwrap_or(""),
                            ),
                        }
                    }
                }
            }
        }
        for (count, unit) in [
            (fields, "个输入项"),
            (views, "个数据视图"),
            (actions, "个操作"),
        ] {
            if count > 0 {
                parts.push(format!("{count} {unit}"));
            }
        }
        summary.label = parts.join(" · ");
        if !field_labels.is_empty() {
            detail(&field_labels.join("、"));
        }
        for line in details {
            if line != summary.label {
                if !summary.label.is_empty() {
                    summary.label.push('\n');
                }
                summary.label.push_str(&line);
            }
        }
        summary.label = excerpt(&summary.label, TURN_CHARS);
        summary
    }

    fn preview(&self) -> String {
        if self.metrics.is_empty() {
            return excerpt(&self.label, 200).replace('\n', " ");
        }
        self.metrics
            .iter()
            .map(|(label, value)| format!("{label} {value}"))
            .collect::<Vec<_>>()
            .join("　")
    }
}

#[derive(Default)]
pub(super) struct Conversation {
    entries: VecDeque<Entry>,
    // One stable entry per response. Completed lines stay visible between
    // fragments and turn into the final entry without replaying the trace.
    live: Option<Entry>,
    pub active: bool,
    started: Option<Instant>,
    elapsed: Duration,
    first: Option<Duration>,
    last_line: u64,
    latest: String,
    phase: String,
    scroll: ScrollHandle,
}

impl Conversation {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn cleared(&mut self, request: &str) {
        self.begin(request, "已清空画布", 0);
        self.started = None;
        self.latest = "已清空画布，原页面和数据保留在历史中".to_owned();
        self.push(
            "Convo",
            "已清空画布，原页面和数据保留在历史中",
            ASSISTANT,
            vec![],
        );
    }

    pub fn undone(&mut self) {
        self.latest = "已撤销删改，恢复原页面布局".to_owned();
        self.phase = "已撤销".to_owned();
        self.push("Convo", "已撤销删改，恢复原页面布局", ASSISTANT, vec![]);
        self.scroll.scroll_to_bottom();
    }

    fn push(&mut self, title: &str, label: &str, color: u32, metrics: Vec<(String, String)>) {
        self.entries.push_back(Entry {
            title: if title.is_empty() { "Agent" } else { title }.to_owned(),
            label: excerpt(label, TURN_CHARS),
            color,
            metrics,
        });
        while self.entries.len() > 96 {
            self.entries.pop_front();
        }
    }

    pub fn shows_notice(&self, text: &str) -> bool {
        self.entries.back().is_some_and(|entry| {
            matches!(entry.title.as_str(), "Convo" | "提示") && entry.label == text
        })
    }

    pub fn begin(&mut self, request: &str, phase: &str, lines: u64) {
        if self.started.is_some() {
            self.push("提示", "上一轮已中断", 0xf4c165, vec![]);
        }
        self.active = true;
        self.live = None;
        self.started = Some(Instant::now());
        self.elapsed = Duration::ZERO;
        self.first = None;
        self.last_line = lines;
        self.latest.clear();
        self.phase = phase.into();
        if !request.trim().is_empty() {
            self.push("你", request, USER, vec![]);
        }
        self.scroll.scroll_to_bottom();
    }

    /// An MCP response can arrive without an explicit user prompt. When
    /// replacing the page retain only the prompt this response belongs to.
    pub fn agent_started(&mut self, replaced: bool, lines: u64) {
        if replaced {
            let keep =
                self.started.is_some() && self.entries.back().is_some_and(|e| e.color == USER);
            let request = keep.then(|| self.entries.pop_back()).flatten();
            self.entries.clear();
            self.entries.extend(request);
        }
        if self.started.is_none() {
            self.begin("", "正在接收", lines);
        } else {
            self.last_line = lines;
            self.status("正在接收");
        }
    }

    pub fn status(&mut self, message: &str) {
        self.phase = message.to_owned();
    }

    pub fn update(&mut self, engine: &Engine, follow: bool) {
        let Some(started) = self.started else { return };
        let stream = engine.response_stream();
        let fresh = stream.trace.received.saturating_sub(self.last_line) as usize;
        let partial = inspector::partial_string(stream.partial());
        if fresh > 0 || partial.is_some() {
            self.first.get_or_insert_with(|| started.elapsed());
            self.phase = if engine.has_replacement() {
                "正在重新设计"
            } else {
                "正在生成"
            }
            .into();
        }
        for entry in stream.trace.lines.iter().rev().take(fresh).rev() {
            if !matches!(entry.origin, Origin::Action | Origin::Agent) {
                continue;
            }
            if let Some(error) = &entry.error {
                self.push("节点校验", &excerpt(error, 220), 0xff9aab, vec![]);
            }
        }
        self.last_line = stream.trace.received;
        if fresh > 0 && engine.can_stop() {
            let summary = TurnSummary::from_stream(stream);
            let errors = engine.turn_errors();
            if errors > 0 {
                self.latest = format!("发现 {errors} 处校验问题，继续接收中");
            } else if !summary.label.is_empty() {
                self.latest = summary.preview();
            }
            self.live = (!summary.label.is_empty()).then(|| Entry {
                title: if errors > 0 {
                    "模型原文 · 校验未通过".into()
                } else if engine.has_replacement() {
                    "新设计预览 · 尚未应用".into()
                } else if engine.title.is_empty() {
                    "Agent".into()
                } else {
                    engine.title.clone()
                },
                label: summary.label,
                metrics: summary.metrics,
                color: if errors > 0 { 0xf4c165 } else { ASSISTANT },
            });
        }
        // Once there is a complete line, keep its preview stable while
        // the next line arrives. The expanded view still shows every token.
        if self.live.is_none()
            && let Some(text) = partial
        {
            self.latest = excerpt(&text, 200).replace('\n', " ");
        }
        if !engine.can_stop() {
            self.elapsed = started.elapsed();
            self.started = None;
            self.live = None;
            self.phase = if engine.state == State::Done && engine.response_error.is_some() {
                "部分生效".to_owned()
            } else {
                engine.state.label().to_owned()
            };
            // Do not make already visible prose disappear on validation
            // failure. Mark it as an unverified claim and put the actual host
            // result in the preview and the final notice.
            let unapplied = engine.has_replacement();
            let summary = TurnSummary::from_stream(stream);
            self.latest = summary.preview();
            if !summary.label.is_empty() {
                if unapplied {
                    self.push(
                        "新设计预览 · 未应用",
                        &summary.label,
                        0xf4c165,
                        summary.metrics,
                    );
                } else if engine.turn_errors() > 0 || engine.state == State::Failed {
                    self.push(
                        "模型原文 · 修改未全部生效",
                        &summary.label,
                        0xf4c165,
                        summary.metrics,
                    );
                } else {
                    self.push(&engine.title, &summary.label, ASSISTANT, summary.metrics);
                }
            }
            let error = engine.response_error.as_deref().unwrap_or(&summary.warning);
            if !error.is_empty() {
                self.push("提示", error, 0xff9aab, vec![]);
                self.latest = excerpt(error, 220);
            } else if engine.owner == Owner::Model
                && engine.state == State::Done
                && let Some(notice) = engine.notice.as_ref().filter(|n| n.ok)
            {
                self.push("Convo", &notice.text, ASSISTANT, vec![]);
            }
            if engine.state == State::Stopped {
                self.push(
                    "提示",
                    if unapplied {
                        "已停止重新设计，原页面和数据已保留"
                    } else {
                        "已停止生成"
                    },
                    0xf4c165,
                    vec![],
                );
                self.latest.clear();
            }
        }
        if follow {
            self.scroll.scroll_to_bottom();
        }
    }

    pub fn preview(&self) -> String {
        if self.latest.is_empty() {
            self.phase.clone()
        } else {
            self.latest.clone()
        }
    }

    pub fn timing(&self) -> String {
        fn duration(value: Duration) -> String {
            if value < Duration::from_secs(1) {
                format!("{} ms", value.as_millis())
            } else {
                format!("{:.1}s", value.as_secs_f32())
            }
        }
        let elapsed = self.started.map_or(self.elapsed, |start| start.elapsed());
        let progress = format!("{} · {}", self.phase, duration(elapsed));
        if let Some(first) = self.first {
            format!("{progress} · 首段 {}", duration(first))
        } else {
            progress
        }
    }

    pub fn contents(&self, partial: &str) -> String {
        self.entries
            .iter()
            .chain(&self.live)
            .map(|entry| {
                let mut text = format!("{}　{}", entry.title, entry.label);
                for (label, value) in &entry.metrics {
                    text.push_str(&format!("\n{label}　{value}"));
                }
                text
            })
            .chain(
                self.started
                    .and_then(|_| inspector::partial_string(partial)),
            )
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn body(&self, stream: &Stream, cx: &Context<View>) -> AnyElement {
        let viewport = column()
            .id("conversation")
            .min_h_0()
            .flex_1()
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .on_scroll(cx.listener(|view, event: &ScrollEvent, _, context| {
                if event.delta.pixel_delta(px(18.)).y > px(0.) {
                    view.follow = false;
                    context.notify();
                }
            }));
        let mut list = column().flex_shrink_0().w_full().gap(px(12.)).p(px(14.));
        for entry in self.entries.iter().chain(&self.live) {
            let mut block = column()
                .flex_shrink_0()
                .gap(px(5.))
                .child(strong(entry.title.clone(), 11.5, entry.color).truncate())
                .child(text(entry.label.clone(), 13.5, 0xe8efff).w_full());
            if !entry.metrics.is_empty() {
                let mut metrics = column()
                    .mt(px(3.))
                    .gap(px(7.))
                    .rounded(px(9.))
                    .bg(rgb(0x1b3048))
                    .p(px(11.));
                for (label, value) in &entry.metrics {
                    metrics = metrics.child(
                        row()
                            .gap(px(10.))
                            .child(
                                text(label.clone(), 12.5, 0xb5c7de)
                                    .flex_1()
                                    .min_w_0()
                                    .truncate(),
                            )
                            .child(
                                strong(value.clone(), 14., 0x8ee3cd)
                                    .max_w(relative(0.6))
                                    .truncate(),
                            ),
                    );
                }
                block = block.child(metrics);
            }
            list = list.child(block);
        }
        if self.started.is_some() {
            if let Some(value) = inspector::partial_string(stream.partial()) {
                list = list.child(text(format!("{value}▏"), 13.5, 0xaccbff).flex_shrink_0());
            }
            list = list.child(
                row()
                    .gap(px(8.))
                    .flex_shrink_0()
                    .child(spin(14., 0x8eb5ff))
                    .child(text(self.phase.clone(), 12., CODE_MUTE)),
            );
        }
        viewport
            .child(list)
            .vertical_scrollbar(&self.scroll)
            .into_any_element()
    }

    pub fn follow(&self) {
        self.scroll.scroll_to_bottom();
    }
}

#[cfg(test)]
mod tests {
    use super::{Conversation, Engine, Origin, Owner, json};

    #[test]
    fn streamed_lines_stay_visible_across_partial_nodes_revisions_and_completion() {
        let mut engine = Engine::default();
        let mut transcript = Conversation::default();
        let mut id = engine
            .begin_external(Owner::Model, "模型", true, None)
            .unwrap();
        transcript.begin("建一个表", "请求中", 0);
        let chunk = |engine: &mut Engine, transcript: &mut Conversation, part: &str| {
            engine.external_chunk(id, part.as_bytes()).unwrap();
            transcript.update(engine, true);
            transcript.contents(engine.response_stream().partial())
        };
        let visible = chunk(
            &mut engine,
            &mut transcript,
            r#"{"id":"a","type":"text","props":{"text":"第一段"#,
        );
        assert!(visible.contains("第一段"));
        let visible = chunk(&mut engine, &mut transcript, "说明\"}}\n");
        assert!(visible.contains("第一段说明"));
        let visible = chunk(
            &mut engine,
            &mut transcript,
            r#"{"id":"school","type":"field","props":{"label":"学校"#,
        );
        assert!(visible.contains("第一段说明") && visible.contains("学校"));
        assert_eq!(transcript.preview(), "第一段说明");
        let visible = chunk(
            &mut engine,
            &mut transcript,
            r#"","bind":"/school"}}
{"id":"grade","type":"field","props":{"label":"班级","bind":"/grade"}}
{"id":"b","type":"text","props":{"text":"第二段说明"}}
"#,
        );
        assert!(
            visible.contains("第一段说明\n学校、班级\n第二段说明"),
            "{visible}"
        );
        engine.stream.model.set("/school", json!("未提交的信息"));
        engine.end_external(id, true, "").unwrap();
        transcript.update(&engine, true);
        assert_eq!(visible, transcript.contents(""));
        id = engine
            .begin_external(Owner::Model, "", false, None)
            .unwrap();
        transcript.begin("先改班级，再改学校", "请求中", engine.stream.trace.received);
        engine.external_chunk(id, r#"{"id":"grade","type":"field","props":{"label":"新班级","bind":"/grade"}}
{"id":"school","type":"field","props":{"label":"旧校名","bind":"/school"}}
{"id":"school","type":"field","props":{"label":"新学校","bind":"/school","inputType":"select","options":["选项"]}}
"#.as_bytes()).unwrap();
        transcript.update(&engine, false);
        let text = transcript.contents("");
        assert_eq!(text.matches("第一段说明").count(), 1);
        assert!(text.contains("新班级、新学校（下拉）"), "{text}");
        assert!(!text.contains("旧校名") && !text.contains("未提交的信息"));
        engine.end_external(id, true, "").unwrap();
        transcript.update(&engine, true);
        assert_eq!(text, transcript.contents(""));
    }

    #[test]
    fn rejected_edits_override_success_prose_for_only_the_affected_turn() {
        let mut engine = Engine::default();
        let mut transcript = Conversation::default();
        let id = engine
            .begin_external(Owner::Model, "模型", true, None)
            .unwrap();
        transcript.begin("改下拉框", "正在修改", 0);
        let response = r#"{"id":"subject","type":"field","props":{"bind":"/subject","label":"科目","inputType":"select","options":[]}}
{"id":"other","type":"field","props":{"bind":"/other","label":"其他"}}
{"id":"note","type":"text","props":{"text":"已经全部修改成功"}}"#;
        engine.external_chunk(id, response.as_bytes()).unwrap();
        engine.end_external(id, true, "").unwrap();
        transcript.update(&engine, true);
        let visible = transcript.contents("");
        assert!(visible.contains("节点校验") && visible.contains("1 个输入项"));
        assert!(transcript.preview().contains("1 处节点校验错误"));
        assert!(transcript.timing().contains("部分生效"));
        let original = visible.find("已经全部修改成功").unwrap();
        assert!(visible.find("模型原文 · 修改未全部生效").unwrap() < original);
        assert!(visible.find("1 处节点校验错误").unwrap() > original);
        assert!(!transcript.preview().contains("已经全部修改成功"));
        let id = engine
            .begin_external(Owner::Model, "", false, None)
            .unwrap();
        transcript.begin("修正", "正在修改", engine.stream.trace.received);
        let fix = r#"{"id":"subject","type":"field","props":{"bind":"/subject","label":"科目","inputType":"select","options":["数学"]}}
{"id":"note","type":"text","props":{"text":"已修正科目"}}"#;
        engine.external_chunk(id, fix.as_bytes()).unwrap();
        engine.end_external(id, true, "").unwrap();
        transcript.update(&engine, true);
        assert!(transcript.preview().contains("已修正科目"));
        assert!(engine.response_error.is_none());
    }

    #[test]
    fn a_prose_only_redesign_stays_visible_as_unapplied_not_as_a_result() {
        let mut engine = Engine::default();
        let id = engine
            .begin_external(Owner::Model, "模型", true, None)
            .unwrap();
        engine
            .external_chunk(
                id,
                br#"{"id":"old","type":"field","props":{"label":"old","bind":"/old"}}"#,
            )
            .unwrap();
        engine.end_external(id, true, "").unwrap();
        let id = engine.begin_redesign().unwrap();
        let mut transcript = Conversation::default();
        transcript.begin("先清空这个报表重新设计", "重新设计", 0);
        engine.external_chunk(id, "{\"id\":\"no\",\"type\":\"text\",\"props\":{\"text\":\"当前无法直接清空已有草稿\"}}\n".as_bytes()).unwrap();
        transcript.update(&engine, true);
        assert!(transcript.contents("").contains("当前无法直接清空已有草稿"));
        engine.end_external(id, true, "").unwrap();
        transcript.update(&engine, true);
        let text = transcript.contents("");
        assert_eq!(text.matches("当前无法直接清空已有草稿").count(), 1);
        assert!(text.contains("新设计预览 · 未应用"));
        assert!(transcript.preview().contains("原页面和数据已保留"));
        assert!(engine.stream.forest.nodes.contains_key("old"));
    }

    #[test]
    fn summary_keeps_final_revisions_across_trace_eviction_and_skips_drafts() {
        let mut engine = Engine::default();
        let id = engine
            .begin_external(Owner::Mcp, "月报", true, None)
            .unwrap();
        let mut transcript = Conversation::default();
        transcript.agent_started(true, 0);
        let mut lines = String::from(concat!(
            "{\"id\":\"item\",\"type\":\"field\",\"props\":{\"label\":\"备注\",\"bind\":\"/note\"}}\n",
            "{\"id\":\"card\",\"type\":\"card\",\"props\":{\"title\":\"本月复盘\"}}\n",
            "{\"id\":\"alert\",\"type\":\"text\",\"props\":{\"text\":\"已过期提示\"}}\n",
            "{\"id\":\"stat\",\"type\":\"metric\",\"props\":{\"label\":\"个人统计\",\"aggregate\":\"count\",\"context\":{\"备注\":\"@path:/note\"},\"value\":\"无效草稿\"}}\n"
        ));
        for number in 1..=750 {
            lines.push_str(
                &json!({"id":"days","type":"metric","props":{"label":"运行天数","value":number}})
                    .to_string(),
            );
            lines.push('\n');
        }
        lines.push_str(
            &json!({"id":"alert","type":"text","props":{"text":"更新说明".repeat(800)}})
                .to_string(),
        );
        engine.external_chunk(id, lines.as_bytes()).unwrap();
        engine.stream.model.set("/note", json!("个人笔记"));
        engine.end_external(id, true, "").unwrap();
        engine.insert(r#"{"id":"manual","type":"metric","props":{"label":"手工插入","value":"不应出现"}}"#, Origin::Editor).unwrap();
        transcript.update(&engine, true);
        let text = transcript.contents("");
        assert!(
            text.contains("本月复盘 · 1 个输入项 · 2 个数据视图"),
            "{text}"
        );
        assert_eq!(text.matches("运行天数").count(), 1);
        assert!(text.contains("750") && text.contains(&"更新说明".repeat(800)));
        assert!(text.chars().count() < super::TURN_CHARS);
        for private in ["已过期提示", "无效草稿", "个人笔记", "不应出现", "你　"]
        {
            assert!(!text.contains(private));
        }
        assert_eq!(transcript.preview(), "运行天数 750");
        let previous = engine.stream.trace.received;
        let id = engine.begin_external(Owner::Mcp, "", false, None).unwrap();
        transcript.agent_started(false, previous);
        engine
            .external_chunk(
                id,
                br#"{"id":"days","type":"metric","props":{"label":"Days","value":751}}"#,
            )
            .unwrap();
        engine.end_external(id, true, "").unwrap();
        transcript.update(&engine, true);
        assert_eq!(transcript.contents("").matches("本月复盘").count(), 1);
        assert_eq!(transcript.preview(), "Days 751");
    }

    #[test]
    fn agent_cancellation_cannot_repeat_previous_results_or_uncommitted_text() {
        let mut engine = Engine::default();
        let mut transcript = Conversation::default();
        let id = engine
            .begin_external(Owner::Mcp, "学习", true, None)
            .unwrap();
        transcript.agent_started(true, 0);
        engine
            .external_chunk(id, br#"{"id":"p","type":"progress","props":{"value":64}}"#)
            .unwrap();
        engine.end_external(id, true, "").unwrap();
        transcript.update(&engine, true);
        assert_eq!(transcript.preview(), "进度 64%");
        engine.request_prompt("继续").unwrap();
        transcript.begin("继续", "等待 Agent 响应", 1);
        engine.interrupt();
        transcript.update(&engine, true);
        assert_eq!(transcript.contents("").matches("64%").count(), 1);
        assert!(transcript.contents("").contains("已停止生成"));
        engine.request_prompt("另起一页").unwrap();
        transcript.begin("另起一页", "等待 Agent 响应", 1);
        let id = engine
            .begin_external(Owner::Mcp, "今日", true, None)
            .unwrap();
        transcript.agent_started(true, 0);
        engine.external_chunk(id,b"{\"id\":\"msg\",\"type\":\"text\",\"props\":{\"text\":\"committed\"}}\n{\"text\":\"partial").unwrap();
        transcript.update(&engine, false);
        engine.interrupt();
        transcript.update(&engine, true);
        let text = transcript.contents(engine.stream.partial());
        assert!(
            text.contains("另起一页") && text.contains("committed") && text.contains("已停止生成")
        );
        assert!(!text.contains("64%") && !text.contains("partial") && !text.contains("继续"));
    }
}
