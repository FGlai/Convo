use super::*;

// Colorize even an incomplete token. This is a presentation pass, never a parser.
fn colors(line: &str) -> Vec<(std::ops::Range<usize>, HighlightStyle)> {
    let bytes = line.as_bytes();
    let mut runs = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let start = i;
        let color = match bytes[i] {
            b'"' => {
                i += 1;
                while i < bytes.len() {
                    match bytes[i] {
                        b'\\' => i = (i + 2).min(bytes.len()),
                        b'"' => {
                            i += 1;
                            break;
                        }
                        _ => i += 1,
                    }
                }
                if line[i..].trim_start().starts_with(':') {
                    0x89bafd
                } else if line[..start].trim_end().ends_with("\"type\":") {
                    0xf6c481
                } else {
                    0x87debb
                }
            }
            b'-' | b'0'..=b'9' => {
                i += 1;
                while i < bytes.len()
                    && matches!(bytes[i], b'0'..=b'9' | b'+' | b'-' | b'.' | b'e' | b'E')
                {
                    i += 1;
                }
                0xffc987
            }
            b't' | b'f' | b'n' => {
                while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                    i += 1;
                }
                0xcfafff
            }
            _ => {
                i += 1;
                continue;
            }
        };
        runs.push((
            start..i,
            HighlightStyle {
                color: Some(rgb(color).into()),
                ..Default::default()
            },
        ));
    }
    runs
}

/// Decode only complete characters of a quoted JSON value. A provider can
/// split one escape or a UTF-16 surrogate pair across multiple deltas.
fn string_prefix(part: &str) -> String {
    fn hex_unit(chars: &mut impl Iterator<Item = char>) -> Option<u16> {
        let mut code = 0;
        for _ in 0..4 {
            code = code * 16 + chars.next()?.to_digit(16)? as u16;
        }
        Some(code)
    }

    let mut value = String::new();
    let mut chars = part.chars().take(16_000);
    while let Some(c) = chars.next() {
        match c {
            '"' => break,
            '\\' => match chars.next() {
                Some('n') => value.push('\n'),
                Some('t') => value.push('\t'),
                Some('r') => value.push('\r'),
                Some('b') => value.push('\u{8}'),
                Some('f') => value.push('\u{c}'),
                Some(ch @ ('\\' | '"' | '/')) => value.push(ch),
                Some('u') => {
                    let Some(first) = hex_unit(&mut chars) else {
                        break;
                    };
                    let low = if (0xd800..=0xdbff).contains(&first) {
                        if chars.next() != Some('\\') || chars.next() != Some('u') {
                            break;
                        }
                        let Some(second) = hex_unit(&mut chars) else {
                            break;
                        };
                        Some(second)
                    } else {
                        None
                    };
                    let Some(Ok(ch)) = char::decode_utf16([first].into_iter().chain(low)).next()
                    else {
                        break;
                    };
                    value.push(ch);
                }
                _ => break,
            },
            _ => value.push(c),
        }
    }
    value
}

pub(super) fn partial_string(line: &str) -> Option<String> {
    // A preview cannot modify the scene before validation. Search backwards
    // for a key, skipping string values that happen to equal a key name.
    for key in ["\"message\"", "\"text\"", "\"title\"", "\"label\""] {
        let Some(part) = line.rmatch_indices(key).find_map(|(i, _)| {
            line[i + key.len()..]
                .trim_start()
                .strip_prefix(':')?
                .trim_start()
                .strip_prefix('"')
        }) else {
            continue;
        };
        let value = string_prefix(part);
        if !value.is_empty() {
            return Some(value);
        }
    }
    None
}

/// Prefer JSON property boundaries, then whitespace, then split long tokens.
/// The returned text is purely visual. Copy/export always uses the source.
fn wrap(raw: &str, limit: usize) -> String {
    let mut col = 0;
    let mut display = String::with_capacity(raw.len().min(9000));
    let mut split = None;
    let mut quoted = false;
    let mut escaped = false;
    for (i, c) in raw.chars().enumerate() {
        if i >= 3000 {
            display.push_str(" …（复制可查看完整行）");
            break;
        }
        let n = if c.is_ascii() { 1 } else { 2 };
        if col + n > limit {
            if let Some((at, last)) = split.take().filter(|&(_, last)| last >= limit / 3) {
                display.insert(at, '\n');
                col -= last;
            } else {
                display.push('\n');
                col = 0;
            }
        }
        display.push(c);
        col += n;
        if escaped {
            escaped = false;
            continue;
        }
        if c == '\\' && quoted {
            escaped = true;
            continue;
        }
        if c == '"' {
            quoted = !quoted;
        }
        if (!quoted && matches!(c, ',' | '{' | '[')) || c == ' ' {
            split = Some((display.len(), col));
        }
    }
    display
}

fn code_line(number: u64, raw: &str, active: bool, error: bool, width: f32) -> Div {
    let limit = (((width - 80.) / 7.25) as usize).max(20);
    let mut display = wrap(raw, limit);
    let mut highlights = colors(&display);
    if active {
        let start = display.len();
        display.push('▌');
        highlights.push((
            start..display.len(),
            HighlightStyle {
                color: Some(rgb(0x78a8ff).into()),
                ..Default::default()
            },
        ));
    }
    let code = StyledText::new(display).with_highlights(highlights);
    let accent = if error {
        0xff8796
    } else if active {
        0x89bbff
    } else {
        0x63768f
    };
    let bg = if error {
        0x332434
    } else if active {
        0x1b3150
    } else {
        NIGHT
    };
    row()
        .items_start()
        .flex_shrink_0()
        .w_full()
        .py(px(6.))
        .pr(px(10.))
        .gap(px(12.))
        .bg(rgb(bg))
        .border_l_2()
        .border_color(rgb(if error || active { accent } else { bg }))
        .font_family(MONO)
        .child(
            text(format!("{number:02}"), 12., accent)
                .w(px(40.))
                .text_right()
                .line_height(px(20.))
                .flex_shrink_0(),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .text_size(px(13.))
                .line_height(px(20.))
                .text_color(rgb(0xb5c4dc))
                .child(code),
        )
}

/// Keep the underlying NDJSON intact. Only shape and color the text currently
/// in or near the viewport. Track line numbers to retain the scroll anchor
/// when older records leave the ring buffer or the partial line grows.
pub(super) struct LogView {
    list: ListState,
    width: f32,
    prose: bool,
    first: u64,
    completed: usize,
    partial_len: Option<usize>,
}

impl LogView {
    pub(super) fn new(cx: &Context<View>) -> Self {
        let list =
            ListState::new(0, ListAlignment::Top, px(120.)).with_uniform_item_height(px(84.));
        list.set_follow_mode(FollowMode::Tail);
        let view = cx.weak_entity();
        list.set_scroll_handler(move |_, _, cx| {
            let view = view.clone();
            // The list is borrowed during its scroll callback.
            cx.defer(move |cx| {
                let _ = view.update(cx, |view, cx| {
                    if matches!(view.inspector, Inspect::Raw | Inspect::Text) {
                        let follow = view.raw_log.list.is_following_tail();
                        if follow != view.follow {
                            view.follow = follow;
                            cx.notify();
                        }
                    }
                });
            });
        });
        Self {
            list,
            width: 0.,
            prose: false,
            first: 0,
            completed: 0,
            partial_len: None,
        }
    }

    pub(super) fn clear(&mut self) {
        self.first = 0;
        self.completed = 0;
        self.partial_len = None;
        self.list.reset(0);
    }

    fn draw(
        &mut self,
        stream: &convo::stream::Stream,
        live: bool,
        width: f32,
        follow: bool,
        prose: bool,
    ) -> AnyElement {
        if self.prose != prose {
            self.clear();
            self.prose = prose;
        }
        let trace = &stream.trace;
        let partial = (stream.in_line() || live).then(|| {
            if prose {
                partial_string(stream.partial()).unwrap_or_else(|| "正在接收界面描述…".to_owned())
            } else {
                stream.partial().to_owned()
            }
        });
        let first = trace
            .lines
            .front()
            .map_or(trace.received + 1, |line| line.number);
        let completed = trace.lines.len();
        let total = completed + usize::from(partial.is_some());
        let dropped = first.saturating_sub(self.first) as usize;
        let resize = self.width != width;
        if self.first == 0
            || first < self.first
            || dropped > self.completed
            || self.completed - dropped > completed
        {
            self.list.reset(total);
        } else {
            if dropped > 0 {
                self.list.splice(0..dropped, 0);
            }
            let keep = self.completed - dropped;
            let old_count = self.list.item_count();
            if keep != completed || total != old_count {
                self.list.splice(keep..old_count, total - keep);
            } else if partial.is_some() && self.partial_len != partial.as_ref().map(String::len) {
                self.list.remeasure_items(keep..total);
            }
            if resize {
                self.list.remeasure();
            }
        }
        self.width = width;
        self.first = first;
        self.completed = completed;
        self.partial_len = partial.as_ref().map(String::len);
        if follow && !self.list.is_following_tail() {
            self.list.set_follow_mode(FollowMode::Tail);
        }
        if follow {
            self.list.scroll_to_end();
        }
        let lines = trace.lines.clone();
        let next = trace.received + 1;
        let log = list(self.list.clone(), move |index, _, _| {
            if prose {
                let line = lines.get(index);
                let label = line
                    .map(|entry| entry.caption.as_ref())
                    .or(partial.as_deref())
                    .unwrap_or_default();
                let color = match line {
                    Some(entry) if entry.error.is_some() => 0xff92a3,
                    None => 0x98bcff,
                    _ => 0xe0eafc,
                };
                return row()
                    .items_start()
                    .gap(px(12.))
                    .px(px(16.))
                    .py(px(9.))
                    .child(
                        text(
                            format!("{:02}", line.map_or(next, |entry| entry.number)),
                            12.,
                            CODE_MUTE,
                        )
                        .font_family(MONO)
                        .w(px(34.))
                        .flex_shrink_0(),
                    )
                    .child(
                        text(wrap(label, ((width - 84.) / 8.) as usize), 13.5, color)
                            .flex_1()
                            .min_w_0(),
                    )
                    .into_any_element();
            }
            if let Some(line) = lines.get(index) {
                code_line(line.number, &line.raw, false, line.error.is_some(), width)
                    .into_any_element()
            } else {
                code_line(
                    next,
                    partial.as_deref().unwrap_or_default(),
                    true,
                    false,
                    width,
                )
                .into_any_element()
            }
        })
        .size_full();
        column()
            .id("log-viewport")
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(log)
            .vertical_scrollbar(&self.list)
            .into_any_element()
    }
}

/// Preserve the full value for Copy, while keeping nested records readable and
/// limiting work for a deeply nested action result.
fn data_rows(
    key: &str,
    value: &Value,
    width: f32,
    depth: usize,
    budget: &mut usize,
    rows: &mut Vec<Div>,
) {
    if *budget == 0 {
        return;
    }
    *budget -= 1;
    let (display, color) = match value {
        Value::Bool(true) => ("是".into(), 0x68d7bf),
        Value::Bool(false) => ("否".into(), 0xb3c3dc),
        Value::Number(_) => (pretty_value(value), 0x9cb9ff),
        Value::Array(items) => (format!("{} 项", items.len()), 0xc5d6f2),
        Value::Object(obj) => (format!("{} 个字段", obj.len()), 0xc5d6f2),
        _ if pretty_value(value).trim().is_empty() => ("未填写".into(), CODE_MUTE),
        _ => (pretty_value(value), 0xe6efff),
    };
    let label = key.strip_prefix('/').unwrap_or(key).to_string();
    rows.push(
        row()
            .items_start()
            .gap(px(10.))
            .flex_shrink_0()
            .pl(px(16. + (depth as f32) * 12.))
            .pr(px(16.))
            .py(px(if depth == 0 { 10. } else { 6. }))
            .border_b_1()
            .border_color(rgb(NIGHT_EDGE))
            .child(text(label, 12.5, 0xa6b8d5).w(px(width * 0.36)))
            .child(strong(display, 13., color).flex_1().min_w_0().text_right()),
    );
    if depth >= 5 {
        return;
    }
    if let Value::Object(fields) = value {
        for (k, v) in fields.iter().take(*budget) {
            data_rows(k, v, width, depth + 1, budget, rows);
        }
    } else if let Value::Array(items) = value {
        for (index, item) in items.iter().take(*budget).enumerate() {
            let label = format!("第 {} 项", index + 1);
            if let (Some(name), Some(done)) = (item["text"].as_str(), item["done"].as_bool()) {
                data_rows(
                    name,
                    &json!(if done { "已完成" } else { "待完成" }),
                    width,
                    depth + 1,
                    budget,
                    rows,
                );
            } else {
                data_rows(&label, item, width, depth + 1, budget, rows);
            }
        }
    }
}

impl View {
    pub(super) fn inspector_text(&self) -> String {
        let stream = self.engine.response_stream();
        match self.inspector {
            Inspect::Text if self.conversation.active => {
                self.conversation.contents(stream.partial())
            }
            Inspect::Text => stream
                .trace
                .lines
                .iter()
                .map(|entry| entry.caption.to_string())
                .chain(partial_string(stream.partial()))
                .collect::<Vec<_>>()
                .join("\n"),
            Inspect::Raw => {
                let mut s = stream.trace.text();
                s.push_str(stream.partial());
                s
            }
            Inspect::Data => serde_json::to_string_pretty(&self.data_value()).unwrap_or_default(),
            Inspect::Request => self
                .engine
                .last_request
                .as_ref()
                .and_then(|r| serde_json::to_string_pretty(r).ok())
                .unwrap_or_default(),
        }
    }
    pub(super) fn inspector(&mut self, win: &Window, cx: &Context<Self>) -> impl IntoElement {
        let w = self.inspector_width(win);
        let mut header = row()
            .px(px(14.))
            .h(px(51.))
            .flex_shrink_0()
            .gap(px(4.))
            .border_b_1()
            .border_color(rgb(NIGHT_EDGE));
        let desktop = self.shell.desktop.is_some();
        for (mode, title, glyph) in [
            (
                Inspect::Text,
                if self.weather.is_some() {
                    "摘要"
                } else if self.engine.owner == Owner::Model || self.engine.owner == Owner::Mcp {
                    "对话"
                } else {
                    "文字流"
                },
                "text-align-start",
            ),
            (
                Inspect::Raw,
                if desktop || self.engine.owner != Owner::Demo {
                    "原始流"
                } else {
                    "原始节点"
                },
                "terminal",
            ),
            (Inspect::Data, "数据", "database"),
            (Inspect::Request, "动作", "zap"),
        ] {
            if !desktop && mode == Inspect::Text && !self.supports_summary() {
                continue;
            }
            let on = self.inspector == mode;
            let label = if desktop
                && !on
                && (w < 410. && mode != Inspect::Data || mode == Inspect::Request)
                || !desktop && w < 430. && mode != Inspect::Raw
            {
                ""
            } else {
                title
            };
            let el = button(
                title,
                glyph,
                label,
                if on { Button::DarkOn } else { Button::Dark },
            )
            .h(px(31.))
            .px(px(9.))
            .text_size(px(12.5));
            header = header.child(self.command(
                self.hint(
                    el,
                    match mode {
                        Inspect::Text => "生成的文字与组件摘要",
                        Inspect::Raw => "原始 NDJSON 文字流",
                        Inspect::Data => "本地字段数据、保存记录和回填",
                        Inspect::Request => "最近一次提交",
                    },
                ),
                Cmd::Inspect(mode),
                cx,
            ));
        }
        header = header
            .child(gap())
            .child(self.command(
                self.hint(button("copy", "copy", "", Button::Dark), "复制当前内容"),
                Cmd::Copy,
                cx,
            ))
            .child(self.command(
                self.hint(
                    button("hide-log", "panel-right-close", "", Button::Dark),
                    "收起面板 · Ctrl + B",
                ),
                Cmd::Inspector,
                cx,
            ));
        let stream = self.engine.response_stream();
        let trace = &stream.trace;
        let raw = self.inspector == Inspect::Raw;
        let prose = self.inspector == Inspect::Text;
        let streaming = raw || prose;
        let live = self.engine.can_stop() && self.engine.state != State::Paused;
        let mut body = column()
            .id("source")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.log_scroll);
        if self.inspector == Inspect::Data {
            body = body.child(self.records_view(cx));
            if let Value::Object(data) = self.data_value() {
                let mut rows = Vec::new();
                let mut budget = 240;
                for (key, value) in data {
                    data_rows(&key, &value, w, 0, &mut budget, &mut rows);
                    if budget == 0 {
                        rows.push(
                            text("可使用右上角复制按钮获取完整数据", 12., CODE_MUTE).p(px(12.)),
                        );
                        break;
                    }
                }
                body = body.children(rows);
            }
        } else if !streaming {
            let s = self.inspector_text();
            for (i, line) in s.lines().enumerate() {
                body = body.child(code_line((i + 1) as u64, line, false, false, w));
            }
        }
        if (streaming && trace.received == 0 && !live)
            || (self.inspector == Inspect::Request && self.engine.last_request.is_none())
        {
            body = body.child(
                column()
                    .items_center()
                    .justify_center()
                    .flex_1()
                    .gap(px(10.))
                    .child(icon("braces", 29., 0x6484b4))
                    .child(text(
                        if prose {
                            "在指令框发送消息，文字会逐行显示在这里"
                        } else if raw {
                            "等待首个节点"
                        } else {
                            "点击界面中的操作按钮后查看请求"
                        },
                        13.,
                        CODE_MUTE,
                    )),
            );
        }
        let mut foot = row()
            .h(px(55.))
            .flex_shrink_0()
            .px(px(14.))
            .gap(px(6.))
            .border_t_1()
            .border_color(rgb(NIGHT_EDGE));
        let demo = self.engine.owner == Owner::Demo && self.engine.scene.is_some();
        if demo {
            foot = foot.child(self.command(
                self.hint(
                    button("speed", "gauge", self.engine.speed.label(), Button::Dark).px(px(8.)),
                    "设置模拟流速度",
                ),
                Cmd::Speed,
                cx,
            ));
        }
        if self.engine.pausable() {
            let paused = self.engine.state == State::Paused;
            foot = foot.child(self.command(
                self.hint(
                    button(
                        "pause",
                        if paused { "play" } else { "pause" },
                        "",
                        Button::Dark,
                    ),
                    if paused { "继续" } else { "暂停" },
                ),
                Cmd::Pause,
                cx,
            ));
        }
        if prose && self.can_undo_page_edit() {
            foot = foot.child(self.command(
                self.hint(
                    button("undo-page-edit", "rotate-ccw", "撤销删改", Button::DarkOn),
                    "恢复上次移除或移动前的布局，保留已填写的值",
                ),
                Cmd::UndoPageEdit,
                cx,
            ));
        } else if prose && self.can_repair_response() {
            foot = foot.child(self.command(
                self.hint(
                    button("repair-response", "refresh-cw", "修复本轮", Button::DarkOn),
                    "向当前模型发送一次修复请求，附上节点校验提示",
                ),
                Cmd::RepairResponse,
                cx,
            ));
        }
        foot = foot.child(gap());
        if !self.follow && streaming {
            foot = foot.child(self.command(
                self.hint(
                    button("follow", "arrow-down", "跟随", Button::DarkOn),
                    "回到最新行",
                ),
                Cmd::Follow,
                cx,
            ));
        } else {
            let errors = if prose && self.conversation.active {
                self.engine.turn_errors()
            } else {
                trace.errors
            };
            if errors > 0 {
                foot = foot.child(text(format!("{errors} 错误"), 12., 0xff8b94));
            }
        }
        if desktop || !demo {
            foot = foot.child(text(
                format!(
                    "{} · {} 行",
                    if self.can_repair_response() {
                        "部分生效"
                    } else {
                        self.engine.state.label()
                    },
                    trace.received
                ),
                12.,
                CODE_MUTE,
            ));
        } else {
            foot = foot.child(self.command(
                self.hint(
                    button("fault", "bug", "注入坏节点", Button::Dark).px(px(9.)),
                    "验证解析和组件容错",
                ),
                Cmd::Faults,
                cx,
            ));
        }
        let mut inspector = column()
            .w(px(w))
            .flex_shrink_0()
            .h_full()
            .bg(rgb(NIGHT))
            .child(header);
        if raw {
            if let Some(value) = partial_string(stream.partial()) {
                self.readout = value;
            } else if let Some(value) = stream.last_prose() {
                self.readout = value.chars().take(170).collect();
            } else if !live
                && let Some(value) = stream
                    .forest
                    .iter()
                    .rev()
                    .find(|n| n.kind == Kind::Text && n.text("variant") == "agent")
            {
                self.readout = value.text("text").to_owned();
            }
            let desc = if self.readout.is_empty() {
                if live {
                    "正在接收界面描述…"
                } else {
                    "等待新的生成请求"
                }
            } else {
                &self.readout
            };
            let badge = row()
                .gap(px(7.))
                .child(dot(if live { 0x8db6ff } else { 0x59daba }))
                .child(strong("NDJSON", 11.5, 0x98adc7).font_family(MONO))
                .child(gap())
                .child(text(format!("{} 行", trace.received), 11.5, CODE_MUTE));
            inspector = inspector.child(
                column()
                    .flex_shrink_0()
                    .bg(rgb(0x19263b))
                    .px(px(19.))
                    .py(px(12.))
                    .gap(px(7.))
                    .child(badge)
                    .child(
                        text(desc.to_string(), 12.5, 0xd0ddef)
                            .line_height(px(20.))
                            .max_h(px(60.))
                            .overflow_hidden(),
                    ),
            );
        }
        let body = if prose && self.conversation.active {
            self.conversation.body(stream, cx)
        } else if streaming && (trace.received > 0 || live || stream.in_line()) {
            self.raw_log.draw(stream, live, w, self.follow, prose)
        } else {
            body.vertical_scrollbar(&self.log_scroll).into_any_element()
        };
        inspector.child(body).child(foot)
    }
}

#[cfg(test)]
mod preview_tests {
    use super::partial_string;

    #[test]
    fn json_escapes_never_flash_as_literals_or_drop_the_visible_prefix() {
        for (part, expected) in [
            (r"科目\", "科目"),
            (r"科目\u8b", "科目"),
            (r"科目\u8bed\u6587", "科目语文"),
            (r"科目\uD83D\uDC", "科目"),
            (r"科目\uD83D\uDCDA", "科目📚"),
            (r#"科目\n\"数学\"","style":"body""#, "科目\n\"数学\""),
            (r#"text","other":"text""#, "text"),
        ] {
            let line = format!("{{\"type\":\"text\",\"props\":{{\"text\":\"{part}");
            assert_eq!(partial_string(&line).as_deref(), Some(expected));
        }
    }
}
