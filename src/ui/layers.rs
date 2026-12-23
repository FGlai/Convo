use super::*;
use gpui_kit::base::FocusTrapElement;

impl View {
    pub(super) fn open_menu(&mut self, cmd: Cmd, at: Point<Pixels>) {
        let mut items = Vec::new();
        // Settings contains independent toggles. Their checked state must
        // not scroll the primary actions out of view when opening the menu.
        let settings = matches!(cmd, Cmd::Settings);
        let prefer_above = matches!(
            cmd,
            Cmd::HistoryOptions | Cmd::HistoryStack | Cmd::PanelMenu(_) | Cmd::TabList
        );
        let e = &self.engine;
        match cmd {
            Cmd::PanelMenu(_) | Cmd::GroupMenu(_) | Cmd::FilterMenu | Cmd::QuickMenu => {
                self.organizer_menu(cmd, &mut items)
            }
            Cmd::CardMenu(id) => self.card_menu(&id, &mut items),
            Cmd::TabList => self.tab_menu(&mut items),
            Cmd::FoldMenu => self.fold_menu(&mut items),
            Cmd::HistoryOptions => self.history_options(&mut items),
            Cmd::HistoryStack => self.history_stack(&mut items),
            Cmd::Background => self.background_menu(&mut items),
            Cmd::Speed => {
                for speed in [Speed::Slow, Speed::Normal, Speed::Fast, Speed::Instant] {
                    let label = match speed {
                        Speed::Slow => "0.25×  ·  慢速演示",
                        Speed::Normal => "1×  ·  标准",
                        Speed::Fast => "3×  ·  快速",
                        Speed::Instant => "即时完成",
                    };
                    items.push((
                        label.to_string(),
                        "gauge".into(),
                        Cmd::SetSpeed(speed),
                        e.speed == speed,
                    ));
                }
            }
            Cmd::Scenes => {
                for (i, scene) in SCENES.iter().enumerate() {
                    items.push((
                        format!("{}　 Ctrl + {}", scene.label, i + 1),
                        scene.icon.clone(),
                        Cmd::Scene(i),
                        e.scene == Some(i),
                    ));
                }
            }
            Cmd::Tools => {
                let plugins = &self.library.plugins;
                let featured = plugins.shortcuts().map(|(tool, _)| tool);
                for plugin in featured.chain(
                    plugins
                        .all()
                        .iter()
                        .filter(|plugin| plugin.quick_label.is_none()),
                ) {
                    items.push((
                        plugin.name.clone(),
                        plugin.icon.clone(),
                        Cmd::OpenTool(plugin.id.clone()),
                        false,
                    ));
                }
                items.push((
                    "插入独立副本　Ctrl + N".into(),
                    "plus".into(),
                    Cmd::Add,
                    false,
                ));
                if e.owner == Owner::Demo {
                    items.push((
                        "组件演示".into(),
                        "panels-top-left".into(),
                        Cmd::Scenes,
                        false,
                    ));
                }
            }
            Cmd::Settings => {
                let desktop = self.shell.desktop.is_some();
                items.push((
                    if desktop {
                        "切换到窗口模式　 Ctrl + Shift + D"
                    } else {
                        "切换到透明桌面　 Ctrl + Shift + D"
                    }
                    .into(),
                    "panels-top-left".into(),
                    Cmd::Desktop,
                    false,
                ));
                if e.owner != Owner::Mcp {
                    items.push((
                        "个人工作台　Ctrl + J".into(),
                        "layout-dashboard".into(),
                        Cmd::Workbench,
                        false,
                    ));
                    items.push((
                        "历史分组　Ctrl + Shift + H".into(),
                        "folders".into(),
                        Cmd::Board(history::Tab::History),
                        false,
                    ));
                }
                items.push((
                    "卡片管理　Ctrl + Shift + L".into(),
                    "layout-list".into(),
                    Cmd::Board(history::Tab::Cards),
                    false,
                ));
                if desktop {
                    items.push((
                        "添加背景　Ctrl + Shift + G".into(),
                        "image-plus".into(),
                        Cmd::Background,
                        false,
                    ));
                }
                items.push((
                    "使用帮助与开源协议　F1".into(),
                    "info".into(),
                    Cmd::Help(help::Topic::Start),
                    false,
                ));
                if self.can_continue_model() && !e.can_stop() && !e.stream.forest.roots().is_empty()
                {
                    if self.can_undo_page_edit() {
                        items.push((
                            "撤销上次删改".into(),
                            "rotate-ccw".into(),
                            Cmd::UndoPageEdit,
                            false,
                        ));
                    }
                    if self.can_attach_outline() {
                        items.push((
                            "追问附页面 ID 和层级".into(),
                            "layout-list".into(),
                            Cmd::AttachOutline,
                            self.dialog.include_outline,
                        ));
                    }
                    items.push((
                        "重新设计本页…".into(),
                        "refresh-cw".into(),
                        Cmd::DraftRedesign,
                        false,
                    ));
                }
                if desktop && e.owner == Owner::Demo {
                    items.push((
                        "清空画布　 Ctrl + 8".into(),
                        "eraser".into(),
                        Cmd::Scene(7),
                        false,
                    ));
                }
                items.push(("添加组件　 Ctrl + N".into(), "plus".into(), Cmd::Add, false));
                if e.owner != Owner::Mcp && !e.stream.forest.roots().is_empty() {
                    items.push((
                        "保存页面为模板插件…".into(),
                        "blocks".into(),
                        Cmd::SavePagePlugin,
                        false,
                    ));
                }
                items.push(("复制画布 NDJSON".into(), "copy".into(), Cmd::Export, false));
                items.push((
                    "复制 MCP 配置".into(),
                    "plug-zap".into(),
                    Cmd::CopyMcp,
                    false,
                ));
                if e.owner != Owner::Mcp {
                    items.push((
                        "本机工具　Ctrl + T".into(),
                        "blocks".into(),
                        Cmd::Tools,
                        false,
                    ));
                    items.push((
                        "新标签页　 Ctrl + Shift + N".into(),
                        "message-square-plus".into(),
                        Cmd::NewConversation,
                        false,
                    ));
                    items.push((
                        "选择模型".into(),
                        "plug".into(),
                        Cmd::Connection,
                        self.config.is_some(),
                    ));
                }
                items.push((
                    "展开文字流　 Ctrl + B".into(),
                    "square-terminal".into(),
                    Cmd::Inspector,
                    if desktop {
                        self.desktop.inspector && !self.desktop.collapsed
                    } else {
                        self.log_open
                    },
                ));
                if e.owner != Owner::Mcp {
                    items.push((
                        "历史面板　 Ctrl + H".into(),
                        "rotate-ccw-clock".into(),
                        Cmd::History,
                        self.has_history(),
                    ));
                    items.push((
                        "备份本地历史库…".into(),
                        "database".into(),
                        Cmd::Backup,
                        false,
                    ));
                }
                items.push(("置顶显示".into(), "pin".into(), Cmd::Pin, self.shell.pinned));
                if !desktop {
                    items.push((
                        "桌面小窗".into(),
                        "picture-in-picture-2".into(),
                        Cmd::Compact,
                        self.shell.compact,
                    ));
                }
                items.push((
                    if desktop {
                        "收起面板　 Ctrl + Shift + B"
                    } else {
                        "指令栏　 Ctrl + Shift + B"
                    }
                    .into(),
                    "fold-vertical".into(),
                    Cmd::Bar,
                    desktop && self.desktop.collapsed,
                ));
                items.push((
                    "鼠标穿透　 Ctrl + Alt + X".into(),
                    "mouse-pointer-2".into(),
                    Cmd::Pass,
                    self.shell.pass,
                ));
                if self.shell.can_toggle {
                    items.push((
                        "隐藏　 Ctrl + Alt + 空格".into(),
                        "eye-off".into(),
                        Cmd::Visibility,
                        false,
                    ));
                }
                if e.owner == Owner::Demo {
                    items.push(("注入坏节点".into(), "bug".into(), Cmd::Faults, false));
                }
                if e.can_stop() {
                    items.push(("中断　 Esc".into(), "square".into(), Cmd::Stop, false));
                }
                items.push((
                    format!("Convo {} · 复制程序路径", env!("CARGO_PKG_VERSION")),
                    "info".into(),
                    Cmd::CopyProgramPath,
                    false,
                ));
                items.push(("最小化".into(), "minus".into(), Cmd::Minimize, false));
            }
            Cmd::Parent => {
                let selected = self.editor.as_ref().and_then(|b| b.parent.as_ref());
                items.push((
                    "画布根节点".into(),
                    "layout-dashboard".into(),
                    Cmd::SetParent(None),
                    selected.is_none(),
                ));
                for node in e.stream.forest.iter().filter(|n| n.kind.is_container()) {
                    let label = if node.text("title").is_empty() {
                        node.id.clone()
                    } else {
                        format!("{} · {}", node.text("title"), node.id)
                    };
                    items.push((
                        label,
                        "square".into(),
                        Cmd::SetParent(Some(node.id.clone())),
                        selected == Some(&node.id),
                    ));
                }
            }
            Cmd::Select(id) => {
                if let Some(n) = e.stream.forest.nodes.get(&id)
                    && n.text("inputType") == "select"
                    && let Some(binding) = n.bind()
                {
                    let key = binding.as_ref();
                    let current = e.stream.model.get(key);
                    if !n.array("options").contains(current) {
                        let label = if current.is_null() || current == "" {
                            "未选择".to_owned()
                        } else {
                            format!("保留原值 · {}", pretty_value(current))
                        };
                        items.push((label, String::new(), Cmd::KeepSelection, true));
                    }
                    for value in n.array("options").iter().filter_map(Value::as_str) {
                        items.push((
                            value.to_owned(),
                            String::new(),
                            Cmd::SelectOption {
                                id: id.clone(),
                                path: key.to_owned(),
                                value: value.to_owned(),
                            },
                            current == value,
                        ));
                    }
                }
            }
            _ => (),
        }
        if !items.is_empty() {
            let selected = if settings {
                0
            } else {
                items.iter().position(|i| i.3).unwrap_or_default()
            };
            let scroll = ScrollHandle::new();
            scroll.scroll_to_item(selected);
            self.menu = Some(Menu {
                at,
                prefer_above,
                scroll,
                items,
                selected,
            });
        }
    }

    pub(super) fn popup(&self, win: &Window, cx: &Context<Self>) -> impl IntoElement {
        let menu = self.menu.as_ref().expect("an open popup");
        let area = win.viewport_size();
        let w = px(254.);
        let h = px((menu.items.len() as f32 * 36. + 14.).min(365.));
        let left = (menu.at.x - px(12.))
            .min(area.width - w - px(12.))
            .max(px(10.));
        let top = if menu.at.y + h > area.height - px(18.)
            || (menu.prefer_above && menu.at.y >= h + px(16.) && menu.at.y > area.height / 2.)
        {
            (menu.at.y - h - px(8.)).max(px(8.))
        } else {
            menu.at.y + px(12.)
        };
        let popup = surface()
            .absolute()
            .left(left)
            .top(top)
            .w(w)
            .h(h)
            .occlude()
            .shadow(depth(3))
            .rounded(px(12.))
            .children(self.shell.hit_area(12.))
            .p(px(6.))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.menu = None;
                cx.notify();
            }));
        let mut list = column()
            .id("popup")
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&menu.scroll);
        for (i, (label, glyph, cmd, on)) in menu.items.iter().enumerate() {
            let color = if *on { BLUE } else { INK };
            let item = row()
                .id(("menu", i))
                .rounded(px(7.))
                .h(px(36.))
                .flex_shrink_0()
                .px(px(10.))
                .gap(px(9.))
                .cursor_pointer()
                .when(i == menu.selected, |d| d.bg(rgb(0xf1f5fe)))
                .hover(|d| d.bg(rgb(BLUE_BG)))
                .when(!glyph.is_empty(), |d| d.child(icon(glyph, 15., color)))
                .child(text(label.clone(), 13., color).flex_1().truncate())
                .when(*on, |d| d.child(icon("check", 16., BLUE)));
            list = list.child(self.command(item, cmd.clone(), cx));
        }
        div()
            .absolute()
            .inset_0()
            .occlude()
            .child(popup.child(list.vertical_scrollbar(&menu.scroll)))
    }

    pub(super) fn confirmation(&self, win: &Window, cx: &Context<Self>) -> impl IntoElement {
        let request = self
            .engine
            .confirmation
            .as_ref()
            .expect("a pending confirmation");
        let title = request.confirm.clone();
        let width = (win.viewport_size().width - px(42.)).min(px(440.));
        let mut body = column()
            .id("confirm-values")
            .overflow_y_scroll()
            .min_h_0()
            .max_h(win.viewport_size().height * 0.44)
            .bg(rgb(0xf5f7fb))
            .rounded(px(11.))
            .py(px(8.))
            .px(px(14.));
        let local_form = request.action_id == convo::actions::SAVE_LOCAL_FORM;
        for (key, val) in &request.payload {
            let label = match key.as_str() {
                k if local_form => k,
                "name" | "city" if request.action_id == "stats_weather" => "城市",
                "period" if request.action_id == "stats_weather" => "统计范围",
                "email" => "账单邮箱",
                "seats" => "订阅席位",
                "plan" => "套餐",
                "note" => "备注",
                "renew" => "到期提醒",
                "method" => "跟进方式",
                "name" => "客户",
                "priority" => "优先级",
                "memo" => "沟通要点",
                "owner" => "负责人",
                "brief" => "工作内容",
                "urgent" => "紧急",
                "approver" => "审批人",
                "city" => "目的地",
                "reason" => "出行事由",
                "total" => "预算（元）",
                "message" => "留言",
                k => k,
            };
            let val = pretty_value(val);
            let display = if val.trim().is_empty() {
                "未填写".to_owned()
            } else {
                val
            };
            body = body.child(
                row()
                    .items_start()
                    .py(px(7.))
                    .gap(px(10.))
                    .flex_shrink_0()
                    .child(
                        text(label.to_owned(), 13., MUTED)
                            .w(px(100.))
                            .flex_shrink_0()
                            .truncate(),
                    )
                    .child(strong(display, 13., INK).flex_1().min_w_0().text_right()),
            );
        }
        let sub = if local_form {
            "只保存这份表单的字段。在「数据」中可以查看记录或回填。"
        } else if self.engine.owner != Owner::Mcp && request.action_id == "stats_weather" {
            "仅向 Open-Meteo 查询城市和坐标对应的天气日值，统计在本机完成。"
        } else if self.engine.owner != Owner::Mcp && request.action_id.starts_with("mcp:") {
            "将启动已配置的本地 MCP 服务，并向该工具发送以下参数。"
        } else {
            match self.engine.owner {
                Owner::Demo => "本次提交仅调用本地模拟接口。",
                Owner::Mcp => "确认后会将以下数据提交给已连接的 Agent。",
                Owner::Model if matches!(self.config, Some(Provider::Cli(_))) => {
                    "确认后会将以下数据交给所选的本机 CLI。该 CLI 可能连接云端模型。"
                }
                Owner::Model => "确认后会将以下数据发送至已配置的模型接口。",
            }
        };
        let close = self.command(button("dismiss", "x", "", Button::Subtle), Cmd::Dismiss, cx);
        let card = surface()
            .id("confirmation")
            .track_focus(&self.modal_focus)
            .tab_stop(false)
            .focus_trap("confirm-trap", &self.modal_focus)
            .relative()
            .w(width)
            .max_h(win.viewport_size().height - px(40.))
            .p(px(23.))
            .gap(px(16.))
            .rounded(px(19.))
            .children(self.shell.hit_area(19.))
            .shadow(depth(4))
            .bg(rgba(0xfffffffb))
            .occlude()
            .child(
                row()
                    .gap(px(12.))
                    .child(
                        fill_box()
                            .size(px(39.))
                            .flex_shrink_0()
                            .rounded(px(12.))
                            .bg(rgb(BLUE_BG))
                            .child(icon(
                                if local_form { "database" } else { "send" },
                                19.,
                                BLUE,
                            )),
                    )
                    .child(strong(title, 18., INK).flex_1().min_w_0())
                    .child(close),
            )
            .child(text(sub, 13., MUTED))
            .when(!request.payload.is_empty(), |d| d.child(body))
            .child(
                row()
                    .justify_end()
                    .gap(px(10.))
                    .child(self.command(
                        button("cancel", "", "取消", Button::Plain).w(px(84.)),
                        Cmd::Dismiss,
                        cx,
                    ))
                    .child(
                        self.command(
                            button(
                                "confirm",
                                "check",
                                if local_form {
                                    "确认保存"
                                } else {
                                    "确认提交"
                                },
                                Button::Primary,
                            )
                            .w(px(118.)),
                            Cmd::Confirm,
                            cx,
                        ),
                    ),
            )
            .with_animation(
                ("confirm-entry", request.request_id as usize),
                Animation::new(Duration::from_millis(230)),
                move |card, t| {
                    let p = 1. - (-6.8 * t).exp() * (8.0 * t).cos();
                    card.top(px(18. * (1. - p)))
                        .w(width * (0.96 + 0.04 * p))
                        .opacity((t * 4.).min(1.))
                },
            );
        fill_box()
            .absolute()
            .inset_0()
            .occlude()
            .when(self.shell.desktop.is_none(), |backdrop| {
                backdrop.bg(rgba(0x12223e68))
            })
            .child(card)
    }

    pub(super) fn notification(&self, win: &Window, cx: &Context<Self>) -> impl IntoElement {
        let notice = self.toast.as_ref().expect("a notification");
        let glyph = if notice.ok {
            "circle-check"
        } else {
            "circle-alert"
        };
        let accent = if notice.ok { GREEN } else { RED };
        let msg = notice.text.chars().take(240).collect::<String>();
        row()
            .id("notification")
            .absolute()
            .right(px(22.))
            .bottom(px(
                if self.shell.desktop.is_some()
                    && self.history.tab.is_none()
                    && !self.modal_open()
                    && win.viewport_size().width < px(1390.)
                {
                    192.
                } else {
                    23.
                },
            ))
            .min_h(px(62.))
            .w((win.viewport_size().width - px(44.)).min(px(342.)))
            .gap(px(11.))
            .bg(rgba(0xfffffffa))
            .border_1()
            .border_color(rgba(0xffffffb0))
            .rounded(px(13.))
            .children(self.shell.hit_area(13.))
            .shadow(depth(4))
            .occlude()
            .p(px(12.))
            .pl(px(18.))
            .child(
                div()
                    .absolute()
                    .left(px(0.))
                    .top(px(10.))
                    .bottom(px(10.))
                    .w(px(4.))
                    .rounded_full()
                    .bg(rgb(accent)),
            )
            .child(icon(glyph, 20., accent))
            .child(
                strong(msg, 13., INK)
                    .flex_1()
                    .min_w_0()
                    .max_h(px(120.))
                    .overflow_hidden(),
            )
            .child(self.command(
                button("dismiss-toast", "x", "", Button::Subtle).size(px(26.)),
                Cmd::DismissNotice,
                cx,
            ))
            .with_animation(
                ("toast", self.toast_seq as usize),
                Animation::new(Duration::from_millis(185)),
                |d, t| {
                    d.opacity((t * 3.).min(1.))
                        .right(px(22. - 28. * (1. - t).powi(3)))
                },
            )
    }
}
