use super::*;

impl View {
    fn readable_text(&self, node: &Node, agent: bool, cx: &Context<Self>) -> Div {
        let content = node.text("text");
        let preview = content
            .lines()
            .take(5)
            .collect::<Vec<_>>()
            .join("\n")
            .chars()
            .take(260)
            .collect::<String>();
        let long = preview.len() < content.trim_end().len();
        let open = self.expanded_text.contains(&node.id);
        let visible = if long && !open {
            format!("{preview}…")
        } else {
            content.to_owned()
        };
        column()
            .gap(px(7.))
            .child(text(
                visible,
                if agent { 13.5 } else { 14. },
                if agent { 0x3d5796 } else { 0x3b4b62 },
            ))
            .when(long, |d| {
                d.child(
                    row().child(
                        self.command(
                            button(
                                format!("more-{}", node.id),
                                if open { "chevron-up" } else { "chevron-down" },
                                if open { "收起" } else { "查看全文" },
                                Button::Subtle,
                            )
                            .h(px(26.)),
                            Cmd::ExpandText(node.id.clone()),
                            cx,
                        ),
                    ),
                )
            })
    }

    fn field_label(&self, n: &Node) -> impl IntoElement + use<> {
        let tip = n.text("tooltip");
        row()
            .gap(px(7.))
            .child(strong(n.label("label"), 13., 0x42516a))
            .when(
                n.bind()
                    .is_some_and(|key| self.required.contains(key.as_ref())),
                |d| d.child(strong("*", 13., RED)),
            )
            .when(!tip.is_empty(), |d| {
                d.child(
                    self.hint(
                        fill_box()
                            .id(format!("tip-{}", n.id))
                            .size(px(15.))
                            .cursor_pointer()
                            .rounded_full()
                            .border_1()
                            .border_color(rgb(0xb7c5d6))
                            .hover(|s| s.bg(rgb(BLUE_BG)))
                            .child(strong("?", 10., MUTED).font_family(LATIN)),
                        tip.to_owned(),
                    ),
                )
            })
    }

    fn action_button(&self, node: &Node, header: bool, cx: &Context<Self>) -> impl IntoElement {
        let busy = self.engine.busy.as_ref();
        let mine = busy.is_some_and(|r| r.node_id == node.id);
        let label = if header {
            node.text("actionLabel")
        } else {
            node.text("label")
        };
        let primary = node.text("variant") != "secondary" && node.text("variant") != "ghost";
        let kind = if primary {
            Button::Primary
        } else {
            Button::Plain
        };
        let id = format!("action-{}", node.id);
        let glyph = if !header || mine {
            ""
        } else if node.text("actionId") == "sample" {
            "refresh-cw"
        } else {
            "sparkles"
        };
        let el = button(id, glyph, if mine { "处理中" } else { label }, kind)
            .h(px(if header { 35. } else { 39. }))
            .px(px(17.))
            .when(!header, |b| b.w_full())
            .when(mine, |b| {
                b.child(spin(15., if primary { WHITE } else { BLUE }))
            });
        if busy.is_some() {
            el.opacity(0.62).cursor_default()
        } else {
            self.command(el, Cmd::Action(node.id.clone()), cx)
        }
    }

    fn field(&mut self, n: &Node, win: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let bind = n.bind().unwrap_or_default().into_owned();
        let val = pretty_value(self.engine.stream.model.get(&bind));
        let outer = column().gap(px(7.)).w_full().child(self.field_label(n));
        if matches!(n.text("inputType"), "date" | "datetime") {
            let placeholder = match n.text("placeholder") {
                "" if n.text("inputType") == "datetime" => "选择日期和时间",
                "" => "选择日期",
                hint => hint,
            };
            let el = button(format!("date-{}", n.id), "", "", Button::Plain)
                .w_full()
                .h(px(37.))
                .px(px(12.))
                .justify_between()
                .border_color(rgb(0xd7dfeb))
                .child(
                    if val.is_empty() {
                        text(placeholder.to_owned(), 13., QUIET)
                    } else {
                        text(val, 13., INK)
                    }
                    .truncate(),
                )
                .child(icon("calendar", 15., MUTED));
            return outer
                .child(self.command(el, Cmd::ChooseDate(n.id.clone()), cx))
                .into_any_element();
        }
        if n.text("inputType") == "select" {
            let el = button(format!("select-{}", n.id), "", "", Button::Plain)
                .w_full()
                .h(px(37.))
                .px(px(12.))
                .justify_between()
                .border_color(rgb(0xd7dfeb))
                .child(text(val, 13., INK).truncate())
                .child(icon("chevron-down", 15., MUTED));
            return outer
                .child(self.command(el, Cmd::Select(n.id.clone()), cx))
                .into_any_element();
        }
        let multi = n.text("inputType") == "textarea";
        let numeric = n.text("inputType") == "number";
        let key = format!("{}\n{}\n{}", n.id, bind, n.text("inputType"));
        let placeholder = n.label("placeholder");
        let input = self.inputs.entry(key).or_insert_with(|| {
            if multi {
                let state = cx.new(|cx| {
                    TextareaState::new(win, cx)
                        .rows(3)
                        .placeholder(placeholder)
                        .default_value(val.clone())
                });
                cx.subscribe_in(&state, win, move |view, state, ev: &InputEvent, _, cx| {
                    if matches!(ev, InputEvent::Change) {
                        view.set_field(&bind, json!(state.read(cx).value().to_string()));
                        cx.notify();
                    }
                })
                .detach();
                Control::Multi(state)
            } else {
                let state = cx.new(|cx| {
                    let state = InputState::new(win, cx)
                        .placeholder(placeholder)
                        .default_value(val.clone());
                    if numeric {
                        state.validate(|v, _| {
                            v.is_empty() || v == "-" || v.parse::<f64>().is_ok_and(f64::is_finite)
                        })
                    } else {
                        state
                    }
                });
                cx.subscribe_in(&state, win, move |view, state, ev: &InputEvent, _, cx| {
                    if matches!(ev, InputEvent::Change) {
                        let value = state.read(cx).value();
                        let new = if numeric {
                            value
                                .parse::<i64>()
                                .ok()
                                .map(|v| json!(v))
                                .or_else(|| value.parse::<f64>().ok().map(|v| json!(v)))
                                .unwrap_or(json!(value.to_string()))
                        } else {
                            json!(value.to_string())
                        };
                        view.set_field(&bind, new);
                        cx.notify();
                    }
                })
                .detach();
                Control::Single(state)
            }
        });
        let field = match input {
            Control::Single(state) => {
                let current = state.read(cx).value();
                let equivalent = numeric
                    && current
                        .parse::<f64>()
                        .ok()
                        .zip(val.parse::<f64>().ok())
                        .is_some_and(|(a, b)| a == b);
                if current.as_ref() != val && !equivalent {
                    state.update(cx, |s, cx| s.set_value(val, win, cx));
                }
                Styled::h(Input::new(state).aria_label(n.label("label")), px(37.))
                    .into_any_element()
            }
            Control::Multi(state) => {
                if state.read(cx).value().as_ref() != val {
                    state.update(cx, |s, cx| s.set_value(val, win, cx));
                }
                Textarea::new(state)
                    .aria_label(n.label("label"))
                    .h(px(81.))
                    .into_any_element()
            }
        };
        outer.child(field).into_any_element()
    }

    fn list(&self, n: &Node, cx: &Context<Self>) -> AnyElement {
        let binding = n.bind();
        let key = binding.as_deref();
        let items = key
            .and_then(|k| {
                self.engine
                    .stream
                    .model
                    .get(k)
                    .as_array()
                    .map(Vec::as_slice)
            })
            .unwrap_or_else(|| n.array("items"));
        let mut group = column().gap(px(3.));
        for (i, item) in items.iter().take(200).enumerate() {
            let done = item["done"] == true;
            let label = item
                .as_str()
                .or_else(|| item["text"].as_str())
                .unwrap_or_default()
                .to_string();
            let mut line = row()
                .id(format!("item-{}-{i}", n.id))
                .py(px(7.))
                .px(px(5.))
                .gap(px(11.))
                .rounded(px(8.));
            if let Some(key) = key {
                let check = fill_box()
                    .flex_shrink_0()
                    .size(px(18.))
                    .rounded(px(5.))
                    .border_1()
                    .border_color(rgb(if done { BLUE } else { 0xc3ccdc }))
                    .when(done, |d| d.bg(rgb(BLUE)).child(icon("check", 13., WHITE)));
                line = self.command(
                    line.child(check)
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(0xf4f7fd))),
                    Cmd::Check(key.into(), i),
                    cx,
                );
            } else {
                line = line.child(dot(if done { GREEN } else { BLUE }));
            }
            group = group.child(
                line.child(
                    text(label, 14., if done { QUIET } else { INK })
                        .flex_1()
                        .min_w_0()
                        .when(done, |d| d.line_through()),
                ),
            );
        }
        group.into_any_element()
    }

    fn card(
        &mut self,
        n: &Node,
        width: f32,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tools = !self.floating(&n.id);
        let mut body = if tools {
            panel(format!("card-{}", n.id)).pb(px(4.))
        } else {
            column().id(format!("card-{}", n.id)).gap(px(13.))
        };
        let title = if tools { n.text("title") } else { "" };
        let subtitle = n.text("subtitle");
        let tag = n.text("tag");
        if !title.is_empty() || !subtitle.is_empty() || !tag.is_empty() {
            body = body.child(
                row()
                    .justify_between()
                    .gap(px(6.))
                    .child(
                        column()
                            .gap(px(3.))
                            .flex_1()
                            .when(!title.is_empty(), |d| {
                                d.child(strong(title.to_owned(), 15.5, INK))
                            })
                            .when(!subtitle.is_empty(), |d| {
                                d.child(text(subtitle.to_owned(), 12.5, MUTED))
                            }),
                    )
                    .when(!tag.is_empty(), |d| {
                        d.child(pill(tag.to_owned(), MUTED, 0xf2f5fa))
                    }),
            );
        }
        for id in self.engine.stream.forest.children(&n.id).to_vec() {
            if self.in_flow(&id)
                && let Some(child) = self.render_node(
                    &id,
                    (width - if tools { 38. } else { 0. }).max(90.),
                    win,
                    cx,
                )
            {
                body = body.child(div().w_full().flex_shrink_0().child(child));
            }
        }
        if tools {
            body = body.child(
                row()
                    .justify_end()
                    .mt(px(-8.))
                    .child(self.card_tools(&n.id, cx)),
            );
        }
        body.into_any_element()
    }

    fn grid(
        &mut self,
        n: &Node,
        width: f32,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cols = n.number("cols").unwrap_or(2.) as usize;
        let source = self.engine.stream.forest.children(&n.id);
        let children: Vec<_> = source
            .iter()
            .filter(|id| self.in_flow(id))
            .cloned()
            .collect();
        if children.is_empty() && !source.is_empty() {
            return div().into_any_element();
        }
        let metrics = children.iter().all(|id| {
            self.engine
                .stream
                .forest
                .nodes
                .get(id)
                .is_some_and(|n| n.kind == Kind::Metric)
        });
        let cards = children.iter().any(|id| {
            self.engine
                .stream
                .forest
                .nodes
                .get(id)
                .is_some_and(|n| n.kind == Kind::Card)
        });
        let min = if metrics {
            130.
        } else if cards {
            310.
        } else {
            187.
        };
        let cols = cols.min((width / min).floor() as usize).max(1);
        let gap = if width < 550. { 9. } else { 14. };
        let cell_w = (width - (cols - 1) as f32 * gap) / cols as f32;
        let mut grid = column().gap(px(gap));
        if children.is_empty() {
            grid = grid.child(div().flex().gap(px(gap)).children((0..cols).map(|_| {
                fill_box()
                    .h(px(42.))
                    .flex_1()
                    .bg(rgb(BLUE_BG))
                    .border_1()
                    .border_color(rgb(0xcddcff))
                    .rounded(px(8.))
                    .child(text("空栏", 12., BLUE))
            })));
        }
        for chunk in children.chunks(cols) {
            let mut line = div().flex().w_full().gap(px(gap)).items_stretch();
            for id in chunk {
                let cell = if self.shell.desktop.is_some() && n.parent_id.is_none() {
                    self.desktop_card(id, cell_w, win, cx)
                } else {
                    self.render_node(id, cell_w, win, cx)
                };
                if let Some(child) = cell {
                    line = line.child(column().flex_1().child(child));
                }
            }
            // Reserve space for columns still in flight.
            for _ in chunk.len()..cols {
                line = line.child(div().flex_1().min_w_0());
            }
            grid = grid.child(line);
        }
        grid.into_any_element()
    }

    pub(super) fn render_node(
        &mut self,
        id: &str,
        width: f32,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let stream = &self.engine.stream;
        let mut n = stream.forest.nodes.get(id)?.clone();
        if let Some(mode) = self.fold(id)
            && !self.floating(id)
        {
            return Some(self.folded_card(id, mode, width, cx));
        }
        if let Err(hint) = self
            .history
            .analysis
            .populate(&mut n, &stream.forest, &stream.model)
        {
            return Some(
                row()
                    .gap(px(9.))
                    .py(px(10.))
                    .child(icon("database", 16., MUTED))
                    .child(text(hint, 13., MUTED))
                    .into_any_element(),
            );
        }
        let t = |k: &str| n.text(k).to_owned();
        let (fg, bg) = tone(n.text("tone"));
        let element = match n.kind {
            Kind::Card => self.card(&n, width, win, cx),
            Kind::Row => self.grid(&n, width, win, cx),
            Kind::Field => self.field(&n, win, cx),
            Kind::Button => self.action_button(&n, false, cx).into_any_element(),
            Kind::List => self.list(&n, cx),
            Kind::Chart => self.chart(&n, width, cx),
            Kind::Metric => self.metric(&n, width, cx),
            Kind::Toggle => {
                let binding = n.bind()?;
                let key = binding.as_ref();
                let on = self.engine.stream.model.get(key) == true;
                let el = row()
                    .id(format!("toggle-{id}"))
                    .cursor_pointer()
                    .gap(px(10.))
                    .py(px(4.))
                    .child(
                        row()
                            .rounded_full()
                            .w(px(36.))
                            .h(px(21.))
                            .px(px(3.))
                            .bg(rgb(if on { BLUE } else { 0xb9c4d6 }))
                            .when(on, |d| d.justify_end())
                            .child(
                                div()
                                    .rounded_full()
                                    .size(px(15.))
                                    .bg(rgb(WHITE))
                                    .shadow(depth(1)),
                            ),
                    )
                    .child(text(t("label"), 13., INK));
                self.command(el, Cmd::Toggle(key.to_owned()), cx)
                    .into_any_element()
            }
            Kind::Text => match n.text("variant") {
                "h1" => row()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        column()
                            .gap(px(2.))
                            .flex_1()
                            .child(strong(t("text"), if width < 500. { 20. } else { 23. }, INK))
                            .when(!n.text("subtitle").is_empty(), |d| {
                                d.child(text(t("subtitle"), 12.5, MUTED))
                            }),
                    )
                    .when(
                        n.text("actionId") == "sample" && self.engine.can_monitor(),
                        |d| {
                            let active = self.engine.external_id().is_some();
                            let label = if active {
                                "停止采样"
                            } else {
                                "持续采样"
                            };
                            let glyph = if active { "square" } else { "radio" };
                            d.child(self.command(
                                self.hint(
                                    button(
                                        "watch",
                                        glyph,
                                        label,
                                        if active { Button::Warn } else { Button::Plain },
                                    ),
                                    "持续接收模拟读数 · Esc 中断",
                                ),
                                Cmd::Watch,
                                cx,
                            ))
                        },
                    )
                    .when(!n.text("actionLabel").is_empty(), |d| {
                        d.child(self.action_button(&n, true, cx))
                    })
                    .into_any_element(),
                "h2" => strong(t("text"), 18., INK).into_any_element(),
                "muted" => text(t("text"), 13., MUTED).into_any_element(),
                "agent" => row()
                    .gap(px(11.))
                    .px(px(15.))
                    .py(px(13.))
                    .rounded(px(11.))
                    .bg(rgb(0xeaf0ff))
                    .child(icon("sparkles", 17., BLUE))
                    .child(self.readable_text(&n, true, cx).flex_1().min_w_0())
                    .into_any_element(),
                _ => self.readable_text(&n, false, cx).into_any_element(),
            },
            Kind::Divider => row()
                .gap(px(10.))
                .child(div().flex_1().h(px(1.)).bg(rgb(LINE)))
                .when(!n.text("label").is_empty(), |d| {
                    d.child(text(t("label"), 12., MUTED))
                        .child(div().h(px(1.)).flex_1().bg(rgb(LINE)))
                })
                .into_any_element(),
            Kind::Badge => row().child(pill(t("text"), fg, bg)).into_any_element(),
            Kind::Progress => {
                let value = self.engine.stream.model.progress(&n);
                column()
                    .gap(px(7.))
                    .child(
                        row()
                            .justify_between()
                            .child(text(t("label"), 13., 0x495970))
                            .child(
                                strong(format!("{}%", number(value)), 13., INK).font_family(LATIN),
                            ),
                    )
                    .child(
                        div()
                            .h(px(7.))
                            .w_full()
                            .rounded_full()
                            .bg(rgb(0xecf0f6))
                            .child(
                                div()
                                    .h_full()
                                    .rounded_full()
                                    .w(relative(value as f32 / 100.))
                                    .bg(rgb(fg)),
                            ),
                    )
                    .into_any_element()
            }
            Kind::Kv => {
                let mut result = column().gap(px(9.));
                for item in n.array("items") {
                    result = result.child(
                        row()
                            .gap(px(16.))
                            .items_start()
                            .justify_between()
                            .child(text(pretty_value(&item["k"]), 13., MUTED).max_w(relative(0.45)))
                            .child(
                                strong(pretty_value(&item["v"]), 13., INK)
                                    .flex_1()
                                    .text_right()
                                    .min_w_0(),
                            ),
                    );
                }
                result.into_any_element()
            }
            Kind::Avatar => {
                let name = t("name");
                row()
                    .gap(px(14.))
                    .child(
                        fill_box()
                            .size(px(47.))
                            .rounded_full()
                            .bg(rgb(BLUE_BG))
                            .child(strong(name.chars().take(1).collect::<String>(), 21., BLUE)),
                    )
                    .child(
                        column()
                            .gap(px(2.))
                            .child(strong(name, 16., INK))
                            .child(text(t("subtitle"), 13., MUTED)),
                    )
                    .child(gap())
                    .when(!n.text("badge").is_empty(), |d| {
                        d.child(pill(t("badge"), GREEN, 0xe5f9f3))
                    })
                    .into_any_element()
            }
            Kind::Alert | Kind::Error => {
                let (fg, bg) = if n.kind == Kind::Error {
                    tone("error")
                } else {
                    (fg, bg)
                };
                let glyph = if fg == GREEN {
                    "circle-check"
                } else if fg == RED {
                    "triangle-alert"
                } else {
                    "info"
                };
                row()
                    .gap(px(10.))
                    .px(px(14.))
                    .py(px(12.))
                    .rounded(px(10.))
                    .bg(rgb(bg))
                    .child(icon(glyph, 17., fg))
                    .child(text(t("message"), 13., fg).flex_1().min_w_0())
                    .into_any_element()
            }
            Kind::Quote => column()
                .gap(px(6.))
                .border_l_2()
                .border_color(rgb(0xa3b5fc))
                .pl(px(14.))
                .py(px(6.))
                .child(text(t("text"), 14., 0x405168))
                .when(!n.text("author").is_empty(), |d| {
                    d.child(text(t("author"), 12., QUIET))
                })
                .into_any_element(),
            Kind::Timeline => {
                let mut timeline = column().gap(px(17.));
                for (i, item) in n.array("items").iter().enumerate() {
                    timeline = timeline.child(
                        row()
                            .gap(px(12.))
                            .items_start()
                            .child(column().pt(px(6.)).child(dot(if i == 0 {
                                BLUE
                            } else {
                                0xb0c2db
                            })))
                            .child(
                                column()
                                    .flex_1()
                                    .gap(px(5.))
                                    .child(
                                        row()
                                            .justify_between()
                                            .child(strong(pretty_value(&item["title"]), 13.5, INK))
                                            .child(text(pretty_value(&item["time"]), 12., QUIET)),
                                    )
                                    .child(text(pretty_value(&item["desc"]), 13., MUTED)),
                            ),
                    );
                }
                timeline.into_any_element()
            }
            Kind::Table => table(&n, width),
            Kind::Tooltip => {
                let label = if n.text("label").is_empty() {
                    "查看说明"
                } else {
                    n.text("label")
                };
                let el = row()
                    .id(format!("info-{id}"))
                    .cursor_pointer()
                    .gap(px(6.))
                    .child(icon("circle-question-mark", 15., BLUE))
                    .child(text(label.to_owned(), 13., BLUE));
                self.hint(el, t("text")).into_any_element()
            }
        };
        Some(element)
    }
}

fn table(n: &Node, width: f32) -> AnyElement {
    let cols = n.array("columns");
    let mut table = column().id(format!("table-{}", n.id)).min_w_0().w_full();
    let min_width = width.max(cols.len() as f32 * 87.);
    if min_width > width {
        table = table.pb(px(10.));
    }
    let line = |cells: &[Value], index: Option<usize>| {
        let head = index.is_none();
        let mut row_el = row()
            .min_w(px(min_width))
            .h(px(if head { 27. } else { 32. }))
            .px(px(7.))
            .when(head, |d| d.rounded(px(6.)).bg(rgb(0xf3f6fa)))
            .when(!head, |d| d.hover(|s| s.bg(rgb(0xf6f9ff))));
        let palette = [BLUE, 0x26b3a4, 0x9469e8, 0xf2ae48, 0x7ba5db];
        for (i, cell) in cells.iter().enumerate() {
            let el = row()
                .min_w_0()
                .flex_1()
                .gap(px(7.))
                .when(i > 0, |d| d.justify_end())
                .when(i == 0 && !head, |d| {
                    d.child(dot(palette[index.unwrap_or(0) % palette.len()]))
                })
                .child(
                    text(
                        pretty_value(cell),
                        if head { 12. } else { 13. },
                        if head { MUTED } else { INK },
                    )
                    .truncate(),
                );
            row_el = row_el.child(el);
        }
        row_el
    };
    table = table.child(line(cols, None));
    if n.array("rows").is_empty() && !n.text("sourceId").is_empty() {
        table = table.child(text("保存后，记录会显示在这里", 13., QUIET).p(px(10.)));
    }
    for (i, item) in n.array("rows").iter().enumerate() {
        if let Some(cells) = item.as_array() {
            table = table.child(line(cells, Some(i)));
        }
    }
    table.overflow_x_scrollbar().into_any_element()
}
