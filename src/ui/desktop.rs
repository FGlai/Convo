use super::*;

const BAR_HEIGHT: f32 = 52.;
const PREVIEW_HEIGHT: f32 = 36.;
pub(super) const PROMPT_HEIGHT: f32 = 56.;
const GAP: f32 = 9.;
const MARGIN: f32 = 16.;
const DOCK_HEIGHT: f32 = PREVIEW_HEIGHT + BAR_HEIGHT + GAP + PROMPT_HEIGHT;
const DOCK_WIDTH: f32 = 646.;

pub(super) fn width(win: &Window) -> f32 {
    (f32::from(win.viewport_size().width) - 2. * MARGIN).max(0.)
}

pub(super) fn dock_width(win: &Window) -> f32 {
    width(win).min(DOCK_WIDTH)
}

#[derive(Default)]
pub(super) struct Layout {
    pub(super) collapsed: bool,
    pub(super) inspector: bool,
    // Opening the first model response is useful, but do not override a
    // user who chose to keep the desktop canvas at full width.
    pub(super) keep_inspector_closed: bool,
    pub(super) narrow: bool,
    pub(super) minimized: bool,
    pub(super) drag: Option<Point<Pixels>>,
    origin: Option<Point<Pixels>>,
    pub(super) card_drag: Option<cards::Drag>,
}

impl Layout {
    fn side_width(&self, win: &Window) -> Option<f32> {
        let available = width(win);
        (self.inspector && available >= 870.).then(|| (available * 0.32).clamp(356., 460.))
    }

    pub(super) fn panel_width(&self, win: &Window) -> f32 {
        self.side_width(win).unwrap_or_else(|| {
            if self.narrow {
                dock_width(win)
            } else {
                width(win)
            }
        })
    }
}

impl View {
    fn desktop_origin(&self, win: &Window) -> Point<Pixels> {
        let screen = win.viewport_size();
        let mut origin = self.desktop.origin.unwrap_or_else(|| {
            point(
                (screen.width - px(dock_width(win))) / 2.,
                screen.height - px(DOCK_HEIGHT + 26.),
            )
        });
        origin.x = origin
            .x
            .max(px(MARGIN))
            .min(screen.width - px(dock_width(win) + MARGIN));
        origin.y = origin
            .y
            .max(px(MARGIN))
            .min(screen.height - px(DOCK_HEIGHT + MARGIN));
        origin
    }
}

struct DesktopHint {
    label: SharedString,
    mask: native::Mask,
}

impl Render for DesktopHint {
    fn render(&mut self, win: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child(
            div()
                .relative()
                .m(px(10.))
                .px(px(10.))
                .py(px(5.))
                .max_w(px(320.).min(win.viewport_size().width - px(22.)))
                .max_h(win.viewport_size().height / 2.)
                .overflow_hidden()
                .rounded(px(8.))
                .bg(rgb(NIGHT))
                .font_family(FONT)
                .child(self.mask.area(8.))
                .child(text(self.label.clone(), 12.5, WHITE)),
        )
    }
}

impl View {
    fn desktop_window_button(&self, labeled: bool, cx: &Context<Self>) -> Stateful<Div> {
        let button = button(
            "desktop-window",
            "app-window",
            if labeled { "窗口" } else { "" },
            Button::Soft,
        )
        .gap(px(4.))
        .px(px(6.))
        .text_size(px(12.5))
        .aria_label("切换到窗口模式");
        self.command(
            self.hint(button, "切换到窗口模式 · Ctrl + Shift + D"),
            Cmd::Desktop,
            cx,
        )
    }

    fn stream_preview(&self, win: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let stream = self.engine.response_stream();
        let expanded = self.desktop.inspector
            && !self.desktop.collapsed
            && (!self.conversation.active || self.inspector == Inspect::Text);
        let live = self.engine.can_stop();
        let accent = match self.engine.state {
            State::Failed => RED,
            State::Done if self.engine.response_error.is_some() => AMBER,
            State::Done => GREEN,
            State::Paused | State::Stopped => AMBER,
            _ => BLUE,
        };
        let preview = self
            .conversation
            .active
            .then(|| self.conversation.preview())
            .or_else(|| inspector::partial_string(stream.partial()))
            .or_else(|| {
                stream
                    .trace
                    .lines
                    .back()
                    .map(|line| line.caption.chars().take(200).collect())
            })
            .unwrap_or_else(|| {
                if live {
                    "等待首段输出…".into()
                } else {
                    "发送指令后在这里查看输出".into()
                }
            });
        let preview = row()
            .id("stream-preview")
            .h(px(PREVIEW_HEIGHT))
            .flex_shrink_0()
            .px(px(16.))
            .gap(px(9.))
            .cursor_pointer()
            .hover(|style| style.bg(rgb(0xeaf0ff)))
            .border_b_1()
            .border_color(rgb(LINE))
            .when(self.engine.owner != Owner::Mcp, |bar| {
                let item = button(
                    "history-toggle",
                    "rotate-ccw-clock",
                    if dock_width(win) >= 540. {
                        "历史"
                    } else {
                        ""
                    },
                    if self.has_history() {
                        Button::Soft
                    } else {
                        Button::Subtle
                    },
                )
                .h(px(26.))
                .px(px(6.))
                .gap(px(4.))
                .text_size(px(12.));
                bar.child(self.command(
                    self.hint(
                        self.shelf_context_menu(item, cx),
                        "显示或收起历史 · Ctrl + H\n右键选择卡片布局",
                    ),
                    Cmd::History,
                    cx,
                ))
            })
            .when(self.desktop.minimized, |bar| {
                if let Some(id) = self.history.id() {
                    let restore = button(
                        "restore-current",
                        "chevron-up",
                        if dock_width(win) >= 540. {
                            "展开当前"
                        } else {
                            ""
                        },
                        Button::Soft,
                    )
                    .h(px(26.))
                    .px(px(6.))
                    .gap(px(3.))
                    .text_size(px(12.));
                    bar.child(self.command(
                        self.hint(restore, "展开当前面板"),
                        Cmd::TogglePanel(id.to_owned()),
                        cx,
                    ))
                } else {
                    bar
                }
            })
            .when(width(win) > DOCK_WIDTH && !self.desktop.minimized, |bar| {
                let item = button(
                    "canvas-width",
                    if self.desktop.narrow {
                        "maximize-2"
                    } else {
                        "minimize-2"
                    },
                    if self.desktop.narrow {
                        "铺满"
                    } else {
                        "收窄"
                    },
                    Button::Subtle,
                )
                .h(px(26.))
                .px(px(6.))
                .gap(px(4.))
                .text_size(px(12.));
                bar.child(self.command(
                    self.hint(item, "切换整屏宽度 · Ctrl + Shift + F"),
                    Cmd::CanvasWidth,
                    cx,
                ))
            })
            .child(
                self.background_button(
                    button(
                        "background",
                        "image-plus",
                        if dock_width(win) >= 601. {
                            "背景"
                        } else {
                            ""
                        },
                        Button::Subtle,
                    )
                    .h(px(26.))
                    .px(px(6.))
                    .gap(px(4.))
                    .text_size(px(12.)),
                    cx,
                ),
            )
            .child(
                self.desktop_window_button(dock_width(win) >= 540., cx)
                    .h(px(26.)),
            )
            .when(
                self.engine.owner == Owner::Demo
                    && !self.browser_tabs_visible()
                    && dock_width(win) >= 540.,
                |bar| {
                    let create = button("local-new-tab", "plus", "标签", Button::Soft)
                        .h(px(26.))
                        .px(px(6.))
                        .gap(px(3.))
                        .text_size(px(12.));
                    bar.child(self.command(
                        self.hint(create, "新标签页 · Ctrl + Shift + N"),
                        Cmd::NewConversation,
                        cx,
                    ))
                },
            )
            .child(dot(accent))
            .child(strong("文字流", 12.5, INK))
            .child(text(preview, 12.5, 0x526482).flex_1().min_w_0().truncate())
            .when(live || stream.trace.received > 0, |bar| {
                bar.child(text(
                    if self.conversation.active {
                        self.conversation.timing()
                    } else {
                        format!(
                            "{} · {} 行",
                            self.engine.state.label(),
                            stream.trace.received
                        )
                    },
                    11.5,
                    accent,
                ))
            })
            .child(strong(if expanded { "收起" } else { "展开" }, 12., BLUE))
            .child(icon(
                if expanded {
                    "chevron-down"
                } else {
                    "chevron-up"
                },
                14.,
                BLUE,
            ));
        let cmd = if self.conversation.active {
            Cmd::ShowConversation
        } else {
            Cmd::Inspector
        };
        self.command(preview, cmd, cx)
    }

    pub(super) fn hint(
        &self,
        element: Stateful<Div>,
        label: impl Into<SharedString>,
    ) -> Stateful<Div> {
        let Some(desktop) = &self.shell.desktop else {
            return hint(element, label);
        };
        let mask = desktop.mask.clone();
        let label = label.into();
        element
            .tooltip(move |_, cx| {
                cx.new(|_| DesktopHint {
                    label: label.clone(),
                    mask: mask.clone(),
                })
                .into()
            })
            .tooltip_show_delay(Duration::from_millis(280))
    }

    fn desktop_bar(&self, win: &Window, cx: &Context<Self>) -> impl IntoElement {
        let size = dock_width(win);
        let origin = self.desktop_origin(win);
        let grip = row()
            .id("desktop-move")
            .h_full()
            .gap(px(8.))
            .cursor_grab()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, event: &MouseDownEvent, _, _| {
                    view.desktop.drag = Some(event.position - origin);
                }),
            )
            .child(icon("grip-vertical", 15., QUIET))
            .child(logo());
        let mut bar = row()
            .h(px(BAR_HEIGHT))
            .flex_shrink_0()
            .px(px(10.))
            .gap(px(4.))
            .child(grip)
            .when(self.engine.owner != Owner::Mcp, |bar| {
                bar.child(self.workbench_button(size >= 604., cx))
            })
            .child(rule());
        if self.engine.owner == Owner::Demo {
            for (index, (plugin, label)) in self.library.plugins.shortcuts().take(3).enumerate() {
                if size < 540. {
                    break;
                }
                let active = self.is_open_tool(&plugin.id) && !self.desktop.collapsed;
                let color = if active { BLUE } else { 0x47566e };
                let item = row()
                    .id(("desktop-tool", index))
                    .h(px(32.))
                    .flex_shrink_0()
                    .px(px(9.))
                    .gap(px(6.))
                    .rounded(px(9.))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(0xeaf0ff)))
                    .when(active, |item| item.bg(rgb(0xe5edff)))
                    .child(icon(&plugin.icon, 16., color))
                    .when(size >= 642., |item| {
                        item.child(strong(
                            label.chars().take(2).collect::<String>(),
                            13.,
                            color,
                        ))
                    });
                bar = bar.child(self.command(
                    self.hint(item, format!("打开{}，继续上次的记录", plugin.name)),
                    Cmd::OpenTool(plugin.id.clone()),
                    cx,
                ));
            }
            bar = bar.child(self.command(
                self.hint(
                    button("desktop-tools", "chevron-down", "", Button::Subtle).px(px(8.)),
                    "全部本机工具 · Ctrl + T",
                ),
                Cmd::Tools,
                cx,
            ));
        } else {
            bar = bar.child(
                strong(self.engine.title.clone(), 13., INK)
                    .min_w_0()
                    .truncate(),
            );
            if self.engine.owner == Owner::Model {
                bar = bar.child(
                    self.command(
                        self.hint(
                            button(
                                "new-conversation",
                                "message-square-plus",
                                if size >= 522. { "新页面" } else { "" },
                                Button::Subtle,
                            )
                            .px(px(8.)),
                            "新页面 · Ctrl + Shift + N",
                        ),
                        Cmd::NewConversation,
                        cx,
                    ),
                );
            }
        }
        bar.child(gap())
            .child(self.command(
                self.hint(
                    button("desktop-add", "plus", "", Button::Subtle),
                    "组件与录入模板 · Ctrl + N",
                ),
                Cmd::Add,
                cx,
            ))
            .child(
                self.command(
                    self.hint(
                        button(
                            "desktop-fold",
                            "fold-vertical",
                            if size >= 468. || self.engine.owner != Owner::Model {
                                "收起面板"
                            } else {
                                "收起"
                            },
                            Button::Soft,
                        )
                        .px(px(9.)),
                        "收起为悬浮条 · Ctrl + Shift + B",
                    ),
                    Cmd::Bar,
                    cx,
                ),
            )
            .child(self.command(
                self.hint(
                    button("desktop-menu", "ellipsis", "", Button::Subtle),
                    "桌面设置",
                ),
                Cmd::Settings,
                cx,
            ))
            .child(self.command(
                self.hint(
                    button("desktop-exit", "x", "", Button::Subtle),
                    "退出 Convo",
                ),
                Cmd::Close,
                cx,
            ))
    }

    fn folded_panel(&self, win: &Window, cx: &Context<Self>) -> Div {
        let origin = self.desktop_origin(win);
        let live = self.engine.can_stop();
        let size = if live { 350. } else { 314. };
        let grip = row()
            .id("folded-grip")
            .h_full()
            .gap(px(5.))
            .cursor_grab()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, event: &MouseDownEvent, _, _| {
                    view.desktop.drag = Some(event.position - origin);
                }),
            )
            .child(icon("grip-vertical", 14., QUIET))
            .child(logo());
        row()
            .absolute()
            .left(origin.x + px((dock_width(win) - size) / 2.))
            .top(origin.y + px(DOCK_HEIGHT - 50.))
            .h(px(50.))
            .w(px(size))
            .px(px(9.))
            .gap(px(6.))
            .bg(rgb(WHITE))
            .rounded(px(18.))
            .children(self.shell.hit_area(18.))
            .child(grip)
            .child(text(
                self.engine.state.label(),
                12.,
                if live { BLUE } else { MUTED },
            ))
            .child(gap())
            .when(live, |panel| {
                panel.child(self.command(
                    button("folded-stop", "square", "", Button::Warn),
                    Cmd::Stop,
                    cx,
                ))
            })
            .child(self.desktop_window_button(true, cx))
            .child(
                self.command(
                    self.hint(
                        button(
                            "desktop-unfold",
                            "unfold-vertical",
                            "展开面板",
                            Button::Primary,
                        )
                        .px(px(9.)),
                        "展开面板 · Ctrl + Shift + B",
                    ),
                    Cmd::Bar,
                    cx,
                ),
            )
            .child(self.command(
                button("folded-close", "x", "", Button::Subtle).w(px(24.)),
                Cmd::Close,
                cx,
            ))
    }

    pub(super) fn desktop_card(
        &mut self,
        id: &str,
        width: f32,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let forest = &self.engine.stream.forest;
        let node = forest.nodes.get(id)?;
        if let Some(mode) = self.fold(id) {
            return Some(self.folded_card(id, mode, width, cx));
        }
        let separate_cells =
            node.kind == Kind::Row && node.parent_id.is_none() && !forest.children(id).is_empty();
        let framed = matches!(
            node.kind,
            Kind::Card | Kind::Metric | Kind::Alert | Kind::Error
        ) || node.kind == Kind::Text && node.text("variant") == "agent";
        let padding = if framed || separate_cells { 0. } else { 16. };
        if separate_cells && forest.children(id).iter().all(|child| !self.in_flow(child)) {
            return None;
        }
        let tools = !separate_cells && !matches!(node.kind, Kind::Card | Kind::Metric);
        let gutter = if tools { 79. } else { 0. };
        let element = self.render_node(id, (width - 2. * padding - gutter).max(40.), win, cx)?;
        let key = id.to_owned();
        Some(
            column()
                .relative()
                .w_full()
                .flex_shrink_0()
                .when(!separate_cells, |card| {
                    card.rounded(px(14.))
                        .bg(rgb(WHITE))
                        .p(px(padding))
                        .children(self.shell.hit_area(14.))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |view, e: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                view.open_menu(Cmd::CardMenu(key.clone()), e.position);
                                cx.notify();
                            }),
                        )
                })
                .child(if tools {
                    row()
                        .items_end()
                        .gap(px(6.))
                        .child(column().flex_1().child(element))
                        .child(self.card_tools(id, cx).mr(px(if framed { 5. } else { 0. })))
                        .into_any_element()
                } else {
                    element
                })
                .into_any_element(),
        )
    }

    fn desktop_cards(
        &mut self,
        content_width: f32,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut cards = column()
            .id("desktop-cards")
            .min_h_0()
            .gap(px(GAP))
            .overflow_y_scroll()
            .track_scroll(&self.stage_scroll)
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|view, event: &MouseDownEvent, _, cx| {
                    view.open_menu(Cmd::Settings, event.position);
                    cx.notify();
                }),
            );
        for id in self.engine.stream.forest.roots().to_vec() {
            if self.in_flow(&id)
                && let Some(card) = self.desktop_card(&id, content_width, win, cx)
            {
                cards = cards.child(card);
            }
        }
        if !self.history.layout.hidden.is_empty() {
            let label = format!("{} 张已隐藏", self.history.layout.hidden.len());
            cards = cards.child(
                row().justify_center().child(
                    row()
                        .relative()
                        .rounded(px(10.))
                        .bg(rgb(WHITE))
                        .p(px(3.))
                        .children(self.shell.hit_area(10.))
                        .child(self.command(
                            button("manage-hidden", "eye-off", &label, Button::Subtle),
                            Cmd::Board(history::Tab::Cards),
                            cx,
                        ))
                        .child(self.command(
                            button("show-hidden", "eye", "全部显示", Button::Soft),
                            Cmd::ShowHiddenCards,
                            cx,
                        )),
                ),
            );
        }
        cards.vertical_scrollbar(&self.stage_scroll)
    }

    // Observe drags in capture phase, even when a floating card, a child
    // input or the inspector occludes the canvas. This adds no hit region.
    fn drag_events(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let view = cx.weak_entity();
        canvas(
            |_, _, _| (),
            move |_, _, win, _| {
                let target = view.clone();
                win.on_mouse_event(move |event: &MouseMoveEvent, phase, win, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let _ = target.update(cx, |view, cx| {
                        view.drag_card(event, win, cx);
                        if let Some(offset) = view.desktop.drag {
                            if event.dragging() {
                                view.desktop.origin = Some(event.position - offset);
                                cx.notify();
                            } else {
                                view.desktop.drag = None;
                            }
                        }
                    });
                });
                win.on_mouse_event(move |event: &MouseUpEvent, phase, win, cx| {
                    if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                        let _ = view.update(cx, |view, cx| {
                            view.desktop.drag = None;
                            view.end_card_drag(win, cx);
                        });
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }

    pub(super) fn desktop_view(
        &mut self,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let origin = self.desktop_origin(win);
        let screen = win.viewport_size();
        let top = px(MARGIN);
        let bottom = screen.height - px(MARGIN);
        let above = origin.y - top - px(GAP);
        let below = bottom - origin.y - px(DOCK_HEIGHT + GAP);
        let show_above = above >= below;
        // Keep the input and the drag handle stationary across all history
        // modes. The shelf follows the dock on the side facing the canvas.
        let shelf = self.history_cards(win, cx);
        let tabs = (self.browser_tabs_visible() && !self.desktop.collapsed)
            .then(|| self.tab_strip(dock_width(win), cx));
        let shelf_height = shelf
            .as_ref()
            .map_or(0., |_| self.shelf_layout(win).height + GAP);
        let tabs_height = tabs.as_ref().map_or(0., |_| 34. + GAP);
        let reserve = px(shelf_height + tabs_height);
        let tabs = tabs.map(|strip| {
            let offset = if show_above {
                origin.y - px(tabs_height)
            } else {
                origin.y + px(DOCK_HEIGHT + GAP)
            };
            strip.absolute().left(origin.x).top(offset)
        });
        let shelf = shelf.map(|strip| {
            let y = if show_above {
                origin.y - reserve
            } else {
                origin.y + px(DOCK_HEIGHT + GAP + tabs_height)
            };
            strip.absolute().left(origin.x).top(y)
        });
        let upper_edge = origin.y - reserve - px(GAP);
        let lower_edge = origin.y + px(DOCK_HEIGHT + GAP) + reserve;
        let available = (above.max(below) - reserve).max(px(0.));

        // The inspector owns a separate column, or a row on smaller displays.
        // It can extend past the dock only on the side where the dock fits.
        let mut left = px(MARGIN);
        let mut content_width = width(win);
        let mut side = None;
        let mut inline = None;
        if !self.desktop.collapsed && self.desktop.inspector {
            let panel = div()
                .relative()
                .rounded(px(14.))
                .overflow_hidden()
                .flex_shrink_0()
                .children(self.shell.hit_area(14.))
                .child(self.inspector(win, cx));
            if let Some(panel_width) = self.desktop.side_width(win) {
                let dock_right = origin.x + px(dock_width(win));
                let on_right = origin.x + dock_right <= screen.width;
                let offset = if on_right {
                    screen.width - px(MARGIN + panel_width)
                } else {
                    left += px(panel_width + GAP);
                    px(MARGIN)
                };
                content_width -= panel_width + GAP;
                let overlaps_dock =
                    origin.x < offset + px(panel_width + GAP) && dock_right + px(GAP) > offset;
                let start = if !show_above && overlaps_dock {
                    lower_edge
                } else {
                    top
                };
                let end = if show_above && overlaps_dock {
                    upper_edge
                } else {
                    bottom
                };
                let height = (end - start).clamp(px(0.), px(620.));
                let preferred = if show_above {
                    origin.y + px(DOCK_HEIGHT) - height
                } else {
                    origin.y
                };
                let y = preferred.min(end - height).max(start);
                side = Some(
                    panel
                        .absolute()
                        .left(offset)
                        .top(y)
                        .w(px(panel_width))
                        .h(height),
                );
            } else {
                let height = (available * 0.48).clamp(px(195.), px(380.)).min(available);
                inline = Some(panel.h(height).w_full());
            }
        }
        if self.desktop.narrow {
            let size = content_width.min(dock_width(win));
            left = origin.x.clamp(left, left + px(content_width - size));
            content_width = size;
        }
        let mut output = column()
            .absolute()
            .left(left)
            .w(px(content_width))
            .max_h(available)
            .gap(px(GAP))
            .when(show_above, |group| group.bottom(screen.height - upper_edge))
            .when(!show_above, |group| group.top(lower_edge));
        if !self.desktop.collapsed {
            if !self.desktop.minimized {
                output = output
                    .child(self.desktop_cards(content_width, win, cx))
                    .children(self.response_error(0., cx));
            }
            output = output.children(inline);
        }
        let dock = if self.desktop.collapsed {
            self.folded_panel(win, cx)
        } else {
            column()
                .absolute()
                .left(origin.x)
                .top(origin.y)
                .w(px(dock_width(win)))
                .gap(px(GAP))
                .child(
                    column()
                        .relative()
                        .flex_shrink_0()
                        .rounded(px(17.))
                        .bg(rgba(0xf9fbfffc))
                        .shadow(depth(3))
                        .overflow_hidden()
                        .children(self.shell.hit_area(17.))
                        .child(self.stream_preview(win, cx))
                        .child(self.desktop_bar(win, cx)),
                )
                .child(self.prompt_box(dock_width(win), cx))
        };
        column()
            .id("desktop")
            .relative()
            .size_full()
            .overflow_hidden()
            .font_family(FONT)
            .text_size(px(14.))
            .text_color(rgb(INK))
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::on_key))
            .child(self.drag_events(cx))
            .child(output)
            .children(side)
            .children(self.floating_cards(win, cx))
            .children(shelf)
            .children(tabs)
            .child(dock)
            .child(self.shell.desktop_mask())
    }
}
