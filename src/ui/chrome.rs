use super::*;

impl View {
    pub(super) fn bar(&self, win: &Window, cx: &Context<Self>) -> impl IntoElement {
        let engine = &self.engine;
        let wide = win.viewport_size().width >= px(505.);
        let color = match engine.state {
            State::Failed => RED,
            State::Stopped | State::Paused => AMBER,
            State::Streaming | State::Waiting => BLUE,
            _ => GREEN,
        };
        let source = match engine.owner {
            Owner::Mcp => "MCP",
            Owner::Model => self.source_label(),
            Owner::Demo => "本地",
        };
        let controls = row()
            .h(px(36.))
            .flex_shrink_0()
            .gap(px(4.))
            .child(
                row()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .gap(px(9.))
                    .window_control_area(WindowControlArea::Drag)
                    .child(logo())
                    .child(strong("Convo", 17., INK).font_family(LATIN))
                    .child(rule())
                    .child(dot(color))
                    .child(strong(engine.state.label(), 12., color))
                    .when(wide, |row| {
                        row.child(text(
                            format!("{} 节点", engine.stream.forest.visible_count()),
                            12.,
                            MUTED,
                        ))
                    }),
            )
            .when(engine.can_stop(), |d| {
                d.child(self.command(
                    hint(button("bar-stop", "square", "", Button::Warn), "中断 · Esc"),
                    Cmd::Stop,
                    cx,
                ))
            })
            .when(self.shell.compact, |d| {
                d.child(
                    self.command(
                        hint(
                            button("bar-compact", "picture-in-picture-2", "", Button::Subtle)
                                .aria_label("展开为小窗"),
                            "展开为小窗 · Ctrl + Shift + B",
                        ),
                        Cmd::Bar,
                        cx,
                    ),
                )
            })
            .child(self.command(
                hint(
                    button("bar-open", "app-window", "窗口模式", Button::Soft).px(px(9.)),
                    if self.shell.compact {
                        "直接打开分栏工作台"
                    } else {
                        "恢复窗口模式 · Ctrl + Shift + B"
                    },
                ),
                // A bar launched with --bar also has a saved compact frame.
                // Cmd::Compact expands the bar first and restores the full window.
                if self.shell.compact {
                    Cmd::Compact
                } else {
                    Cmd::Bar
                },
                cx,
            ))
            .child(self.command(
                hint(button("bar-close", "x", "", Button::Subtle), "关闭"),
                Cmd::Close,
                cx,
            ));
        let (status, fg) = if let Some(note) = &self.toast {
            (note.text.clone(), if note.ok { GREEN } else { RED })
        } else if let Some(text) = super::inspector::partial_string(engine.stream.partial()) {
            (text, INK)
        } else {
            let last = engine
                .stream
                .forest
                .iter()
                .rev()
                .find_map(|n| match n.kind {
                    Kind::Text => Some(n.text("text")),
                    Kind::Alert | Kind::Error => Some(n.text("message")),
                    _ => None,
                });
            (
                last.unwrap_or("输入指令，或切换到窗口模式继续操作。")
                    .chars()
                    .take(160)
                    .collect(),
                INK,
            )
        };
        let input = row()
            .h(px(45.))
            .flex_shrink_0()
            .gap(px(8.))
            .px(px(6.))
            .bg(rgb(WHITE))
            .rounded(px(11.))
            .shadow(depth(1))
            .border_1()
            .border_color(rgb(0xd5deef))
            .child(
                row()
                    .gap(px(5.))
                    .pl(px(5.))
                    .child(icon("sparkles", 16., BLUE))
                    .child(strong(source, 12., BLUE)),
            )
            .child(rule())
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.prompt)
                        .appearance(false)
                        .bordered(false)
                        .aria_label("悬浮指令栏"),
                ),
            )
            .child(self.command(
                hint(
                    button("bar-send", "arrow-up", "", Button::Primary),
                    "发送并展开 · Enter",
                ),
                Cmd::SubmitPrompt,
                cx,
            ));
        column()
            .id("bar")
            .size_full()
            .font_family(FONT)
            .text_color(rgb(INK))
            .justify_between()
            .px(px(14.))
            .py(px(11.))
            .bg(rgba(0xf8fbffec))
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::on_key))
            .child(controls)
            .child(text(status, 13., fg).truncate().w_full())
            .child(input)
    }

    pub(super) fn header(&self, win: &Window, cx: &Context<Self>) -> impl IntoElement {
        let narrow = Self::narrow(win);
        let width = win.viewport_size().width;
        let micro = width < px(660.);
        let mode_icons = width >= px(710.);
        let engine = &self.engine;
        let status = engine.state;
        let (fg, bg) = match status {
            State::Waiting | State::Streaming => (BLUE, BLUE_BG),
            State::Stopped | State::Failed => (RED, 0xffedf1),
            State::Paused => (AMBER, 0xfff4e3),
            _ => (GREEN, 0xe8f8f1),
        };
        let brand = row()
            .h_full()
            .gap(px(10.))
            .flex_shrink_0()
            .window_control_area(WindowControlArea::Drag)
            .child(logo())
            .when(width >= px(505.), |brand| {
                brand.child(
                    strong("Convo", 19., INK)
                        .font_family(LATIN)
                        .font_weight(FontWeight::BOLD),
                )
            });
        let mode_button = |id, glyph, label, tooltip, cmd| {
            let button = button(id, if mode_icons { glyph } else { "" }, label, Button::Soft)
                .gap(px(5.))
                .px(px(if mode_icons { 8. } else { 6. }))
                .aria_label(tooltip);
            self.command(hint(button, tooltip), cmd, cx)
        };
        let modes = row()
            .flex_shrink_0()
            .gap(px(2.))
            .ml(px(if micro { 2. } else { 8. }))
            .rounded(px(9.))
            .bg(rgb(BLUE_BG))
            .child(mode_button(
                "to-desktop",
                "monitor",
                "桌面",
                "切换到透明桌面 · Ctrl + Shift + D",
                Cmd::Desktop,
            ))
            .child(div().w(px(1.)).h(px(16.)).bg(rgb(0xcbd9fd)))
            .child(mode_button(
                "to-bar",
                "panel-bottom",
                "指令栏",
                "只显示悬浮指令栏 · Ctrl + Shift + B",
                Cmd::Bar,
            ));
        let stats = row()
            .gap(px(13.))
            .child(
                row()
                    .gap(px(6.))
                    .h(px(25.))
                    .px(px(9.))
                    .rounded_full()
                    .bg(rgb(bg))
                    .child(dot(fg))
                    .child(strong(status.label(), 12., fg)),
            )
            .when(width >= px(1100.) && !self.is_home(), |el| {
                el.child(self.stat(engine.stream.forest.visible_count().to_string(), "节点"))
                    .child(self.stat(engine.stream.trace.chars.to_string(), "字符"))
            })
            .when(width > px(1170.) && engine.elapsed.as_millis() > 0, |el| {
                el.child(self.stat(format!("{:.2}", engine.elapsed.as_secs_f32()), "s"))
            });
        let mut head = row()
            .w_full()
            .flex_shrink_0()
            .h(px(if micro { 51. } else { 62. }))
            .pl(px(if micro { 12. } else { 21. }))
            .pr(px(9.))
            .border_b_1()
            .border_color(rgb(LINE))
            .bg(rgba(0xfffffffa))
            .gap(px(if width < px(550.) {
                1.
            } else if narrow {
                3.
            } else {
                7.
            }))
            .child(brand)
            .child(modes)
            .child(
                row()
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .window_control_area(WindowControlArea::Drag)
                    .gap(px(13.))
                    .overflow_hidden()
                    .when(width >= px(812.), |d| d.child(rule()).child(stats)),
            );
        if engine.can_stop() {
            head = head.child(self.command(
                hint(
                    button(
                        "stop",
                        "square",
                        if narrow { "" } else { "中断" },
                        Button::Warn,
                    ),
                    "中断当前生成或操作 · Esc",
                ),
                Cmd::Stop,
                cx,
            ));
        }
        if engine.owner == Owner::Demo && (engine.scene.is_some() || self.file_text.is_some()) {
            head = head.child(self.command(
                hint(
                    button(
                        "replay",
                        "rotate-ccw",
                        if narrow { "" } else { "重放" },
                        Button::Plain,
                    ),
                    "重放当前场景 · Ctrl + R",
                ),
                Cmd::Replay,
                cx,
            ));
        } else if engine.owner == Owner::Demo {
            head = head.child(self.command(
                hint(
                    button(
                        "new-page",
                        "message-square-plus",
                        if narrow { "" } else { "新页面" },
                        Button::Plain,
                    ),
                    "新页面 · Ctrl + Shift + N",
                ),
                Cmd::NewConversation,
                cx,
            ));
        }
        head = head.child(self.command(
            hint(
                button(
                    "add",
                    "plus",
                    if narrow { "" } else { "添加组件" },
                    Button::Primary,
                ),
                "组件与录入模板 · Ctrl + N",
            ),
            Cmd::Add,
            cx,
        ));
        if !micro {
            head = head.child(rule());
        }
        let pinned = self.shell.pinned;
        if !self.log_visible(win) || narrow {
            head = head.child(self.command(
                hint(
                    button(
                        "show-log",
                        if self.log_visible(win) {
                            "layout-dashboard"
                        } else {
                            "square-terminal"
                        },
                        "",
                        Button::Subtle,
                    ),
                    "切换界面与模型流 · Ctrl + B",
                ),
                Cmd::Inspector,
                cx,
            ));
        }
        head = head
            .child(self.command(
                hint(
                    button(
                        "pin",
                        "pin",
                        "",
                        if pinned { Button::Soft } else { Button::Subtle },
                    ),
                    if pinned {
                        "已置顶 · 点击取消"
                    } else {
                        "保持窗口在桌面最上层"
                    },
                ),
                Cmd::Pin,
                cx,
            ))
            .child(self.command(
                hint(
                    button(
                        "mini",
                        if self.shell.compact {
                            "maximize-2"
                        } else {
                            "picture-in-picture-2"
                        },
                        "",
                        Button::Subtle,
                    ),
                    if self.shell.compact {
                        "恢复工作台"
                    } else {
                        "切换到桌面悬浮小窗"
                    },
                ),
                Cmd::Compact,
                cx,
            ))
            .child(self.command(
                hint(
                    button("settings", "ellipsis", "", Button::Subtle),
                    "桌面设置和导出",
                ),
                Cmd::Settings,
                cx,
            ));
        if !micro {
            head = head
                .child(rule())
                .child(self.command(
                    hint(button("minimize", "minus", "", Button::Subtle), "最小化"),
                    Cmd::Minimize,
                    cx,
                ))
                .child(self.command(
                    hint(
                        button(
                            "maximize",
                            if win.is_maximized() { "copy" } else { "square" },
                            "",
                            Button::Subtle,
                        ),
                        "最大化 / 还原",
                    ),
                    Cmd::Maximize,
                    cx,
                ));
        }
        head.child(self.command(
            hint(
                button("close", "x", "", Button::Subtle).hover(|s| s.bg(rgb(0xffedf0))),
                "关闭",
            ),
            Cmd::Close,
            cx,
        ))
    }

    fn stat(&self, value: String, name: &str) -> Div {
        row()
            .gap(px(5.))
            .child(strong(value, 13.5, 0x465773).font_family(LATIN))
            .child(text(name.to_owned(), 12., MUTED))
    }

    fn tabs(&self, win: &Window, cx: &Context<Self>) -> impl IntoElement {
        let width = self.stage_width(win);
        let mut bar = row()
            .h(px(51.))
            .flex_shrink_0()
            .px(px(18.))
            .border_b_1()
            .border_color(rgb(LINE))
            .bg(rgba(0xffffffdf))
            .gap(px(4.));
        let engine = &self.engine;
        if self.browser_tabs_visible() {
            let wide = width >= 540.;
            let room = (width - if wide { 150. } else { 104. }).max(0.);
            return bar
                .child(self.tab_strip(room, cx))
                .child(gap())
                .child(self.workbench_button(wide, cx));
        }
        if engine.owner != Owner::Demo {
            let kind = if engine.owner == Owner::Model {
                "模型"
            } else {
                "MCP"
            };
            bar = bar
                .child(icon("plug-zap", 16., BLUE))
                .child(
                    strong(format!("  {kind} · {}", engine.title), 13., INK)
                        .min_w_0()
                        .truncate(),
                )
                .child(gap());
        } else if engine.scene.is_none() && self.file_text.is_none() {
            bar = self.tool_tabs(bar, width, cx);
        } else {
            let available = if width < 660. {
                1
            } else if width < 740. {
                4
            } else if width < 830. {
                5
            } else {
                6
            };
            let mut ids: Vec<_> = (0..available).collect();
            if let Some(i) = engine.scene
                && !ids.contains(&i)
            {
                ids.pop();
                ids.push(i);
            }
            if engine.scene.is_none() {
                bar = bar
                    .child(icon("file", 16., MUTED))
                    .child(strong(engine.title.clone(), 13., INK).truncate());
            } else {
                for i in ids {
                    let scene = &SCENES[i];
                    let on = Some(i) == engine.scene;
                    let color = if on { BLUE } else { MUTED };
                    let tab = row()
                        .id(("tab", i))
                        .justify_center()
                        .gap(px(7.))
                        .h_full()
                        .px(px(11.))
                        .border_b_2()
                        .border_color(if on { rgb(BLUE) } else { rgb(WHITE) })
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(0xf4f7ff)))
                        .child(icon(&scene.icon, 16., color))
                        .child(strong(scene.label.clone(), 13., color).whitespace_nowrap());
                    bar = bar.child(self.command(tab, Cmd::Scene(i), cx));
                }
            }
            let more = row()
                .id("scenes")
                .h(px(33.))
                .px(px(10.))
                .gap(px(5.))
                .rounded(px(8.))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(BLUE_BG)))
                .child(text(
                    if available == 1 {
                        "切换场景"
                    } else {
                        "更多"
                    },
                    13.,
                    MUTED,
                ))
                .child(icon("chevron-down", 14., MUTED));
            bar = bar.child(self.command(more, Cmd::Scenes, cx)).child(gap());
        }
        if self.engine.owner != Owner::Mcp {
            bar = bar
                .child(self.workbench_button(width >= 680. || (485. ..660.).contains(&width), cx));
        }
        if win.viewport_size().width < px(660.) {
            bar = bar
                .child(dot(if engine.can_stop() { BLUE } else { GREEN }))
                .child(text(engine.state.label(), 12., MUTED))
                .when(width >= 460., |d| {
                    d.child(rule())
                        .child(self.stat(engine.stream.forest.visible_count().to_string(), "节点"))
                })
                .when(width >= 560., |d| {
                    d.child(self.stat(engine.stream.trace.chars.to_string(), "字符"))
                });
        }
        bar
    }
    pub(super) fn inspector_width(&self, win: &Window) -> f32 {
        let w = f32::from(win.viewport_size().width);
        if self.shell.desktop.is_some() {
            self.desktop.panel_width(win)
        } else if Self::narrow(win) {
            w
        } else {
            (w * 0.348).clamp(363., 590.)
        }
    }
    pub(super) fn stage_width(&self, win: &Window) -> f32 {
        let w = f32::from(win.viewport_size().width);
        if self.log_visible(win) && !Self::narrow(win) {
            w - self.inspector_width(win)
        } else {
            w
        }
    }
    pub(super) fn stage(&mut self, win: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = self.stage_width(win);
        let pad = if width < 600. { 16. } else { 24. };
        let roots: Vec<_> = self
            .engine
            .stream
            .forest
            .roots()
            .iter()
            .filter(|key| self.in_flow(key))
            .cloned()
            .collect();
        // The scrollbar occupies the whole viewport. Padding on the viewport
        // itself makes GPUI count that padding as overflow on short forms.
        let mut body = column()
            .id("canvas")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.stage_scroll)
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, e: &MouseDownEvent, _, cx| {
                    this.open_menu(Cmd::Settings, e.position);
                    cx.notify();
                }),
            );
        if !self.history.layout.hidden.is_empty() {
            body = body.child(row().justify_center().mt(px(10.)).child(self.command(
                button("manage-hidden", "eye", "管理隐藏卡片", Button::Soft),
                Cmd::Board(history::Tab::Cards),
                cx,
            )));
        }
        if self.is_home() {
            body = body.child(self.tool_home(width, cx));
        } else if roots.is_empty() && self.history.layout.hidden.is_empty() {
            let (label, sub) = match self.engine.owner {
                Owner::Mcp => (
                    "等待 Agent",
                    "连接后使用 ui_begin 和 ui_push 发送界面节点。",
                ),
                Owner::Model if self.engine.state == State::Failed => (
                    "生成失败",
                    "请检查模型连接或修改下方指令，再按 Enter 发送。",
                ),
                Owner::Model if self.engine.state == State::Streaming => {
                    ("等待模型输出", "正在接收界面节点，按 Esc 可中断。")
                }
                Owner::Model => ("描述你需要的界面", "模型的首个有效节点会立即出现在这里。"),
                Owner::Demo => ("从一个组件开始", "选择组件模板，或者粘贴一段 NDJSON。"),
            };
            body = body.child(
                column()
                    .items_center()
                    .justify_center()
                    .flex_1()
                    .gap(px(13.))
                    .child(icon("panels-top-left", 40., BLUE))
                    .child(strong(label, 21., INK))
                    .child(text(sub, 13., MUTED))
                    .child(self.command(
                        button("start-builder", "plus", "添加组件", Button::Primary),
                        Cmd::Add,
                        cx,
                    )),
            );
        }
        for (index, id) in roots.iter().enumerate() {
            if let Some(el) = self.render_node(id, width - 2. * pad, win, cx) {
                body = body.child(
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .px(px(pad))
                        .when(index == 0, |d| d.pt(px(20.)))
                        .pb(px(if index + 1 == roots.len() { 24. } else { 15. }))
                        .child(el),
                );
            }
        }
        let ask = self.prompt_box(width, cx);
        column()
            .flex_1()
            .min_h_0()
            .h_full()
            .child(self.tabs(win, cx))
            .child(body.vertical_scrollbar(&self.stage_scroll))
            .children(self.response_error(pad, cx))
            .children(
                self.history_cards(win, cx)
                    .map(|shelf| row().justify_center().flex_shrink_0().child(shelf)),
            )
            .child(
                div()
                    .px(px(pad))
                    .pt(px(10.))
                    .pb(px(16.))
                    .flex_shrink_0()
                    .child(ask),
            )
    }

    pub(super) fn prompt_box(&self, width: f32, cx: &Context<Self>) -> Div {
        let desktop = self.shell.desktop.is_some();
        let source = self.source_label();
        let selector = row()
            .id("model-source")
            .gap(px(7.))
            .px(px(7.))
            .h(px(32.))
            .rounded(px(7.))
            .child(icon("sparkles", 17., BLUE))
            .when(width >= 440., |selector| {
                selector.child(strong(source, 12.5, BLUE))
            })
            .when(self.engine.owner != Owner::Mcp, |d| {
                d.cursor_pointer().hover(|s| s.bg(rgb(BLUE_BG))).child(icon(
                    "chevron-down",
                    13.,
                    BLUE,
                ))
            });
        let selector = if self.engine.owner == Owner::Mcp {
            self.hint(selector, "已连接 MCP 客户端")
        } else {
            self.command(
                self.hint(selector, "选择本机 CLI、模型 API 或本机工具"),
                Cmd::Connection,
                cx,
            )
        };
        let submit = if desktop && self.engine.can_stop() {
            self.command(
                self.hint(button("stop", "square", "", Button::Warn), "中断 · Esc"),
                Cmd::Stop,
                cx,
            )
        } else {
            self.command(
                self.hint(
                    button("send", "arrow-up", "", Button::Primary),
                    if self.can_continue_model() && !self.engine.stream.forest.nodes.is_empty() {
                        "在当前页继续 · Enter"
                    } else {
                        "发送指令 · Enter"
                    },
                ),
                Cmd::SubmitPrompt,
                cx,
            )
        };
        row()
            .relative()
            .gap(px(6.))
            .h(px(if desktop {
                super::desktop::PROMPT_HEIGHT
            } else {
                48.
            }))
            .flex_shrink_0()
            .px(px(if desktop { 11. } else { 8. }))
            .bg(rgb(WHITE))
            .rounded(px(if desktop { 18. } else { 13. }))
            .border_1()
            .border_color(rgb(0xd5deef))
            .shadow(depth(2))
            .children(self.shell.hit_area(18.))
            .child(selector)
            .when(self.history.temporary(), |bar| {
                bar.child(pill("退出前请备份", RED, 0xffedf1))
            })
            .child(rule())
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.prompt)
                        .appearance(false)
                        .bordered(false)
                        .aria_label("Agent 指令"),
                ),
            )
            .when(self.can_attach_outline() && !self.can_attach_form(), |bar| {
                let on = self.dialog.include_outline;
                bar.child(self.command(self.hint(button("attach-page", if on { "check" } else { "layout-list" },
                    if width < 620. { "" } else if on { "已附结构" } else { "附页面结构" },
                    if on { Button::Primary } else { Button::Subtle }),
                    "把组件 ID、类型和层级附在本页追问中，便于移动和移除。不会发送正文或记录"),
                    Cmd::AttachOutline, cx))
            })
            .when(self.can_attach_form(), |bar| {
                let on = self.dialog.include_form;
                let label = if width < 620. {
                    ""
                } else if on {
                    "已附结构"
                } else {
                    "附表单结构"
                };
                bar.child(self.command(
                    self.hint(
                        button(
                            "attach-form",
                            if on { "check" } else { "layout-list" },
                            label,
                            if on { Button::Primary } else { Button::Subtle },
                        ),
                        if on {
                            "关闭附加历史表单结构"
                        } else {
                            "追问时将字段名、绑定和组件 ID 发给模型，便于原地修改。不含填写值和记录"
                        },
                    ),
                    Cmd::AttachForm,
                    cx,
                ))
            })
            .when(
                self.engine.owner == Owner::Model && (!desktop || self.desktop.collapsed),
                |bar| {
                    bar.child(self.command(
                        self.hint(
                            button(
                                "new-model-page",
                                "message-square-plus",
                                if width >= 640. { "新页面" } else { "" },
                                Button::Subtle,
                            ),
                            "新页面 · Ctrl + Shift + N",
                        ),
                        Cmd::NewConversation,
                        cx,
                    ))
                },
            )
            .child(submit)
    }

    pub(super) fn response_error(&self, pad: f32, cx: &Context<Self>) -> Option<Div> {
        self.engine
            .response_error
            .as_ref()
            .filter(|_| self.engine.state == State::Failed)
            .map(|error| {
                row()
                    .relative()
                    .children(self.shell.hit_area(10.))
                    .mx(px(pad))
                    .mt(px(8.))
                    .py(px(9.))
                    .px(px(12.))
                    .gap(px(8.))
                    .flex_shrink_0()
                    .rounded(px(10.))
                    .bg(rgb(0xffeff2))
                    .child(icon("circle-alert", 16., RED))
                    .child(text(error.clone(), 13., RED).flex_1().min_w_0().truncate())
                    .when(self.engine.owner == Owner::Model, |r| {
                        r.child(self.command(
                            button("configure-on-failure", "plug", "选择模型", Button::Plain),
                            Cmd::Connection,
                            cx,
                        ))
                    })
            })
    }
}
