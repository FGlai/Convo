//! The launcher reads plugin metadata. Tools and their data requirements live
//! in the packs, and the same views are available to the agent and editor.
use super::*;

impl View {
    pub(super) fn is_home(&self) -> bool {
        self.engine.owner == Owner::Demo
            && self.engine.scene.is_none()
            && self.file_text.is_none()
            && self.history.id().is_none()
            && self.engine.stream.forest.roots().is_empty()
            && !self.engine.can_stop()
    }

    pub(super) fn is_open_tool(&self, id: &str) -> bool {
        self.engine
            .stream
            .forest
            .nodes
            .get("tool")
            .is_some_and(|n| n.text("templateSource") == id)
    }

    pub(super) fn tool_tabs(&self, mut bar: Div, width: f32, cx: &Context<Self>) -> Div {
        bar = bar.child(
            self.command(
                self.hint(
                    button("all-tools", "blocks", "本机工具", Button::Soft)
                        .px(px(10.))
                        .child(icon("chevron-down", 14., BLUE)),
                    "打开或继续使用工具 · Ctrl + T",
                ),
                Cmd::Tools,
                cx,
            ),
        );
        let shown = if width >= 730. {
            4
        } else if width >= 640. {
            3
        } else {
            0
        };
        for (index, (plugin, label)) in self.library.plugins.shortcuts().take(shown).enumerate() {
            let active = self.is_open_tool(&plugin.id);
            let tab = button(
                ("quick-tool", index),
                &plugin.icon,
                label,
                if active { Button::Soft } else { Button::Subtle },
            )
            .px(px(9.));
            bar = bar.child(self.command(
                self.hint(tab, plugin.name.clone()),
                Cmd::OpenTool(plugin.id.clone()),
                cx,
            ));
        }
        bar = bar.child(gap());
        if width >= 640. {
            bar = bar.child(
                self.command(
                    button("examples", "panels-top-left", "演示", Button::Subtle)
                        .px(px(7.))
                        .child(icon("chevron-down", 14., MUTED)),
                    Cmd::Scenes,
                    cx,
                ),
            );
        }
        bar
    }

    pub(super) fn tool_home(&self, width: f32, cx: &Context<Self>) -> Div {
        let wide = width >= 610.;
        let pad = if wide { 28. } else { 17. };
        let count = self.library.plugins.all().len();
        let mut page = column()
            .flex_shrink_0()
            .p(px(pad))
            .gap(px(17.))
            .child(
                row()
                    .gap(px(12.))
                    .child(strong("个人工作台", 23., INK))
                    .child(if self.history.temporary() {
                        pill("仅临时保存", RED, 0xffedf1)
                    } else {
                        pill("本机保存", GREEN, 0xe3f6ef)
                    })
                    .child(gap())
                    .child(
                        self.command(
                            button(
                                "open-tool",
                                "blocks",
                                &format!("全部 {count} 个"),
                                Button::Plain,
                            )
                            .child(icon("chevron-right", 14., MUTED)),
                            Cmd::Tools,
                            cx,
                        ),
                    ),
            )
            .child(text(
                "聊一次，反复用。点工具继续上次的记录，或切换模型创建自己的工具。",
                13.,
                MUTED,
            ));
        let palette = [
            (BLUE, BLUE_BG),
            (GREEN, 0xe4f7ef),
            (VIOLET, 0xf1edff),
            (0xbf6b25, 0xfff1df),
        ];
        let featured: Vec<_> = self.library.plugins.shortcuts().take(4).collect();
        for (index, chunk) in featured.chunks(if wide { 2 } else { 1 }).enumerate() {
            let mut line = row().gap(px(16.)).items_stretch();
            for (offset, (plugin, _)) in chunk.iter().enumerate() {
                let i = index * (if wide { 2 } else { 1 }) + offset;
                let (color, background) = palette[i];
                let tile = panel(("launch", i))
                    .flex_1()
                    .min_w_0()
                    .cursor_pointer()
                    .gap(px(10.))
                    .child(
                        row()
                            .gap(px(12.))
                            .child(
                                fill_box()
                                    .size(px(38.))
                                    .flex_shrink_0()
                                    .bg(rgb(background))
                                    .rounded(px(11.))
                                    .child(icon(&plugin.icon, 21., color)),
                            )
                            .child(strong(plugin.name.clone(), 16., INK).truncate().flex_1())
                            .child(icon("arrow-up-right", 17., color)),
                    )
                    .child(text(plugin.description.clone(), 13., MUTED));
                line = line.child(self.command(tile, Cmd::OpenTool(plugin.id.clone()), cx));
            }
            page = page.child(line);
        }
        let mut more = row().gap(px(8.)).flex_wrap();
        for (i, plugin) in self
            .library
            .plugins
            .all()
            .iter()
            .enumerate()
            .filter(|(_, p)| p.quick_label.is_none())
            .take(8)
        {
            more = more.child(
                self.command(
                    self.hint(
                        button(("more-tool", i), &plugin.icon, &plugin.name, Button::Plain)
                            .px(px(11.))
                            .max_w(px(216.))
                            .overflow_hidden(),
                        plugin.description.clone(),
                    ),
                    Cmd::OpenTool(plugin.id.clone()),
                    cx,
                ),
            );
        }
        page.child(strong("更多工具", 15., INK).mt(px(3.)))
            .child(more)
            .child(
                row()
                    .gap(px(10.))
                    .flex_wrap()
                    .mt(px(5.))
                    .child(self.command(
                        button("home-add", "plus", "添加模板副本", Button::Primary),
                        Cmd::Add,
                        cx,
                    ))
                    .child(self.command(
                        button("home-connect", "sparkles", "用模型生成工具", Button::Soft),
                        Cmd::Connection,
                        cx,
                    )),
            )
    }

    pub(super) fn home_side(&self, win: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let mut side = column()
            .id("home-side")
            .w(px(self.inspector_width(win)))
            .flex_shrink_0()
            .bg(rgb(NIGHT))
            .p(px(24.))
            .gap(px(16.))
            .overflow_y_scroll()
            .child(
                row()
                    .gap(px(10.))
                    .child(icon("rotate-ccw-clock", 19., 0x95b8ff))
                    .child(strong("继续使用", 18., WHITE))
                    .child(gap())
                    .child(self.command(
                        button("all-panels", "folders", "全部历史", Button::DarkOn),
                        Cmd::Board(history::Tab::History),
                        cx,
                    )),
            );
        if self.history.cards.is_empty() {
            side = side.child(
                column()
                    .gap(px(9.))
                    .bg(rgb(0x1c2a42))
                    .border_1()
                    .border_color(rgb(0x2d405d))
                    .rounded(px(13.))
                    .p(px(17.))
                    .child(strong("还没有保存的页面", 15., 0xe1ebff))
                    .child(text(
                        "打开任意工具后，就能在这里找回草稿、记录和布局。",
                        13.,
                        0xb3c3dc,
                    )),
            );
        }
        for (i, card) in self.history.cards.iter().take(5).enumerate() {
            let button = row()
                .id(("resume", i))
                .gap(px(10.))
                .rounded(px(11.))
                .p(px(13.))
                .bg(rgb(0x1c2a42))
                .hover(|s| s.bg(rgb(0x273954)))
                .cursor_pointer()
                .child(
                    column()
                        .gap(px(4.))
                        .flex_1()
                        .child(strong(card.title.clone(), 14., WHITE).truncate())
                        .child(
                            text(format!("{}    {}", card.group, card.time), 12., CODE_MUTE)
                                .truncate(),
                        ),
                )
                .child(icon("chevron-right", 16., 0xa8c2ff));
            side = side.child(self.command(button, Cmd::RestorePanel(card.id.clone()), cx));
        }
        side = side
            .child(div().mt(px(6.)).h(px(1.)).bg(rgb(NIGHT_EDGE)))
            .child(strong("常用操作", 15., 0xe1ebff));
        for (i, (label, key, cmd)) in [
            ("打开本机工具", "Ctrl + T", Cmd::Tools),
            ("新建页面", "Ctrl + Shift + N", Cmd::NewConversation),
            ("添加组件和模板", "Ctrl + N", Cmd::Add),
            ("管理固定入口", "Ctrl + J", Cmd::Workbench),
        ]
        .into_iter()
        .enumerate()
        {
            let item = row()
                .id(("shortcut", i))
                .gap(px(6.))
                .cursor_pointer()
                .rounded(px(7.))
                .py(px(4.))
                .hover(|s| s.bg(rgb(NIGHT_EDGE)))
                .child(text(label, 13., 0xc9d8f4))
                .child(gap())
                .child(pill(key, 0xbad0ff, 0x213252));
            side = side.child(self.command(item, cmd, cx));
        }
        side.child(gap())
            .child(self.command(
                button("home-backup", "database", "备份本地历史库…", Button::DarkOn),
                Cmd::Backup,
                cx,
            ))
            .child(text(
                "表单记录仅保存在本机。请把备份存放在可信位置。",
                12.,
                CODE_MUTE,
            ))
    }
}
