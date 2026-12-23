//! Personal workspace and menus use the same panel ids as the history strip.
use super::*;
mod form;
pub(super) use form::Edit;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tab {
    Shortcuts,
    History,
    Cards,
}

const PAGE_SIZE: usize = 10;

/// The workspace has its own cursor. Filtering must not change which
/// collapsed panels can be reached on the desktop.
#[derive(Default)]
pub(super) struct Catalog {
    pub(super) page: usize,
    pub(super) filter: Option<String>,
    items: Vec<storage::Summary>,
    more: bool,
    seq: u64,
    scroll: ScrollHandle,
    search: Option<Entity<InputState>>,
    query: String,
}

impl History {
    pub(super) fn pinned(&self, id: &str) -> bool {
        self.workbench.iter().any(|p| p.id == id)
    }

    fn panel(&self, id: &str) -> Option<&storage::Summary> {
        self.cards
            .iter()
            .chain(&self.workbench)
            .chain(&self.catalog.items)
            .find(|p| p.id == id)
    }
}

impl View {
    pub(in crate::ui) fn browse(&mut self, page: usize, win: &Window, cx: &mut Context<Self>) {
        if self.history.tab != Some(Tab::History) || self.engine.owner == Owner::Mcp {
            return;
        }
        let Some(store) = self.history.store.as_ref() else {
            return;
        };
        let catalog = &mut self.history.catalog;
        catalog.seq += 1;
        let seq = catalog.seq;
        let receiver = store.browse(
            page * PAGE_SIZE,
            PAGE_SIZE,
            catalog.filter.clone(),
            catalog.query.clone(),
        );
        cx.spawn_in(win, async move |view, cx| {
            if let Ok(result) = receiver.recv().await {
                let _ = view.update_in(cx, |view, win, cx| {
                    let catalog = &mut view.history.catalog;
                    if catalog.seq != seq {
                        return;
                    }
                    if result.items.is_empty() && page > 0 {
                        view.browse(page - 1, win, cx);
                        return;
                    }
                    if catalog.page != page
                        || catalog.items.first().map(|p| &p.id)
                            != result.items.first().map(|p| &p.id)
                    {
                        catalog.scroll.set_offset(Point::default());
                    }
                    catalog.items = result.items;
                    catalog.more = result.more;
                    catalog.page = page;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(in crate::ui) fn filter_group(
        &mut self,
        filter: Option<String>,
        win: &Window,
        cx: &mut Context<Self>,
    ) {
        self.history.catalog.filter = filter;
        self.browse(0, win, cx);
    }

    fn prepare_search(&mut self, win: &mut Window, cx: &mut Context<Self>) {
        if self.history.catalog.search.is_some() {
            return;
        }
        let search = cx.new(|cx| InputState::new(win, cx).placeholder("搜索标题、摘要或分组"));
        cx.subscribe_in(&search, win, |view, input, ev: &InputEvent, win, cx| {
            if !matches!(ev, InputEvent::Change) {
                return;
            }
            let catalog = &mut view.history.catalog;
            catalog.query = input.read(cx).value().to_string();
            catalog.page = 0;
            catalog.seq += 1;
            let seq = catalog.seq;
            cx.spawn_in(win, async move |view, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let _ = view.update_in(cx, |view, win, cx| {
                    if view.history.catalog.seq == seq {
                        view.browse(0, win, cx);
                    }
                });
            })
            .detach();
        })
        .detach();
        self.history.catalog.search = Some(search);
    }

    pub(in crate::ui) fn open_board(
        &mut self,
        tab: Option<Tab>,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if tab == Some(Tab::History) {
            self.prepare_search(win, cx);
        }
        self.history.tab = tab;
        self.history.change += 1;
        if tab.is_some() {
            self.desktop.collapsed = false;
            self.load_workbench(win, cx);
            self.load_history(self.history.page, win, cx);
            if tab == Some(Tab::History)
                && let Some(search) = &self.history.catalog.search
            {
                win.focus(&search.focus_handle(cx), cx);
            } else {
                win.focus(&self.focus, cx);
            }
        } else {
            win.focus(&self.prompt.focus_handle(cx), cx);
        }
    }

    pub(in crate::ui) fn workbench_button(&self, wide: bool, cx: &Context<Self>) -> Div {
        row()
            .gap(px(1.))
            .flex_shrink_0()
            .rounded(px(9.))
            .bg(rgb(BLUE_BG))
            .child(
                self.command(
                    self.hint(
                        button(
                            "workbench",
                            "layout-dashboard",
                            if wide { "工作台" } else { "" },
                            Button::Soft,
                        )
                        .gap(px(4.))
                        .px(px(6.))
                        .h(px(31.))
                        .text_size(px(12.5)),
                        "个人工作台 · Ctrl + J",
                    ),
                    Cmd::Workbench,
                    cx,
                ),
            )
            .child(
                self.command(
                    self.hint(
                        button("shortcuts", "chevron-down", "", Button::Soft)
                            .w(px(21.))
                            .h(px(31.)),
                        "快捷菜单 · Ctrl + Shift + J",
                    ),
                    Cmd::QuickMenu,
                    cx,
                ),
            )
    }

    pub(in crate::ui) fn organizer_menu(&self, cmd: Cmd, items: &mut MenuItems) {
        let h = &self.history;
        match cmd {
            Cmd::QuickMenu => {
                for p in &h.workbench {
                    let label = if p.group == "未分组" {
                        p.title.clone()
                    } else {
                        format!("{} · {}", p.group, p.title)
                    };
                    items.push((
                        label,
                        "bookmark".into(),
                        Cmd::RestorePanel(p.id.clone()),
                        false,
                    ));
                }
                items.push((
                    "管理快捷入口".into(),
                    "layout-dashboard".into(),
                    Cmd::Board(Tab::Shortcuts),
                    false,
                ));
                items.push((
                    "从历史添加".into(),
                    "bookmark-plus".into(),
                    Cmd::Board(Tab::History),
                    false,
                ));
                items.push((
                    "管理卡片".into(),
                    "layout-list".into(),
                    Cmd::Board(Tab::Cards),
                    false,
                ));
                if self.shell.desktop.is_some() {
                    items.push((
                        "添加背景".into(),
                        "image-plus".into(),
                        Cmd::Background,
                        false,
                    ));
                }
            }
            Cmd::PanelMenu(id) => {
                let pinned = h.pinned(&id);
                items.push((
                    "追加内容…".into(),
                    "notebook-pen".into(),
                    Cmd::AppendPanel(id.clone()),
                    false,
                ));
                items.push((
                    if pinned {
                        "移除快捷入口"
                    } else {
                        "加入个人工作台"
                    }
                    .into(),
                    if pinned {
                        "bookmark-minus"
                    } else {
                        "bookmark-plus"
                    }
                    .into(),
                    Cmd::PinPanel(id.clone(), !pinned),
                    false,
                ));
                items.push((
                    "移至分组…".into(),
                    "folder-input".into(),
                    Cmd::GroupMenu(id.clone()),
                    false,
                ));
                items.push((
                    "重命名面板…".into(),
                    "pencil".into(),
                    Cmd::EditPanelName(id.clone()),
                    false,
                ));
                if let Some(index) = h.workbench.iter().position(|p| p.id == id) {
                    if index > 0 {
                        items.push((
                            "快捷入口前移".into(),
                            "arrow-up".into(),
                            Cmd::MoveShortcut(id.clone(), true),
                            false,
                        ));
                    }
                    if index + 1 < h.workbench.len() {
                        items.push((
                            "快捷入口后移".into(),
                            "arrow-down".into(),
                            Cmd::MoveShortcut(id.clone(), false),
                            false,
                        ));
                    }
                }
                if h.id() == Some(&id) {
                    items.push((
                        "管理面板内的卡片".into(),
                        "layout-list".into(),
                        Cmd::Board(Tab::Cards),
                        false,
                    ));
                }
                items.push((
                    "管理历史".into(),
                    "folders".into(),
                    Cmd::Board(Tab::History),
                    false,
                ));
                items.push((
                    "删除面板及记录…".into(),
                    "trash".into(),
                    Cmd::ConfirmPanelDelete(id),
                    false,
                ));
            }
            Cmd::GroupMenu(id) => {
                items.push((
                    "新建分组…".into(),
                    "folder-plus".into(),
                    Cmd::GroupName(id.clone()),
                    false,
                ));
                let selected = h.panel(&id).map(|p| p.group.as_str());
                for name in std::iter::once("未分组").chain(
                    h.groups
                        .iter()
                        .map(|(name, _)| name.as_str())
                        .filter(|&name| name != "未分组"),
                ) {
                    items.push((
                        name.into(),
                        "folder".into(),
                        Cmd::SetGroup(id.clone(), name.to_owned()),
                        selected == Some(name),
                    ));
                }
            }
            Cmd::FilterMenu => {
                if let Some(group) = &h.catalog.filter
                    && group != "未分组"
                {
                    items.push((
                        "重命名此分组…".into(),
                        "pencil".into(),
                        Cmd::EditGroupName(group.clone()),
                        false,
                    ));
                    items.push((
                        "解散此分组…".into(),
                        "folder-minus".into(),
                        Cmd::DissolveGroup(group.clone()),
                        false,
                    ));
                }
                items.push((
                    "全部分组".into(),
                    "folders".into(),
                    Cmd::FilterGroup(None),
                    h.catalog.filter.is_none(),
                ));
                for (name, count) in &h.groups {
                    items.push((
                        format!("{name}  ·  {count}"),
                        "folder".into(),
                        Cmd::FilterGroup(Some(name.clone())),
                        h.catalog.filter.as_ref() == Some(name),
                    ));
                }
            }
            _ => (),
        }
    }

    pub(in crate::ui) fn organizer(&self, win: &Window, cx: &Context<Self>) -> impl IntoElement {
        let tab = self.history.tab.unwrap_or(Tab::Shortcuts);
        let size = win.viewport_size();
        let w = (size.width - px(32.)).min(px(632.));
        let wide = w >= px(530.);
        let h = (size.height - px(42.)).min(px(580.));
        let n = self.history.workbench.len();
        let mut head = row()
            .gap(px(10.))
            .child(logo())
            .child(strong("个人工作台", 19., INK))
            .child(gap());
        if self.engine.owner != Owner::Mcp {
            head = head.child(
                self.command(
                    self.hint(
                        button(
                            "launch-menu",
                            "menu",
                            if wide { "快捷菜单" } else { "" },
                            Button::Plain,
                        )
                        .h(px(30.))
                        .px(px(9.)),
                        "快捷菜单 · Ctrl + Shift + J",
                    ),
                    Cmd::QuickMenu,
                    cx,
                ),
            );
        }
        if self.shell.desktop.is_some() {
            head = head.child(self.background_button(
                button("board-image", "image-plus", "", Button::Plain).size(px(30.)),
                cx,
            ));
        }
        head = head.child(self.command(
            self.hint(
                button("board-close", "x", "", Button::Subtle).size(px(30.)),
                "关闭 · Esc",
            ),
            Cmd::Workbench,
            cx,
        ));
        let mut tabs = row()
            .gap(px(6.))
            .p(px(4.))
            .bg(rgb(0xeff3fa))
            .rounded(px(11.));
        for (index, (target, name, glyph)) in [
            (Tab::Shortcuts, format!("快捷入口  {n}"), "bookmark"),
            (Tab::History, "历史分组".to_string(), "folders"),
            (Tab::Cards, "卡片管理".to_string(), "layout-list"),
        ]
        .into_iter()
        .enumerate()
        {
            if self.engine.owner == Owner::Mcp && target != Tab::Cards {
                continue;
            }
            let active = tab == target;
            let color = if active { BLUE } else { MUTED };
            let item = row()
                .id(("work-tab", index))
                .flex_1()
                .gap(px(6.))
                .h(px(34.))
                .justify_center()
                .rounded(px(8.))
                .cursor_pointer()
                .when(active, |d| d.bg(rgb(WHITE)).shadow(depth(1)))
                .hover(|d| d.bg(rgb(0xf9fbff)))
                .when(wide, |d| d.child(icon(glyph, 16., color)))
                .child(strong(name, 13., color));
            tabs = tabs.child(self.command(item, Cmd::Board(target), cx));
        }
        let (toolbar, content) = match tab {
            Tab::Shortcuts => self.shortcuts(wide, cx),
            Tab::History => self.history_list(wide, cx),
            Tab::Cards => self.card_list(wide, cx),
        };
        let list = column()
            .id(("board-scroll", tab as usize))
            .when(tab == Tab::History, |d| {
                d.track_scroll(&self.history.catalog.scroll)
            })
            .min_h_0()
            .flex_1()
            .overflow_y_scroll()
            .child(content.flex_shrink_0().pr(px(4.)));
        let list = if tab == Tab::History {
            list.vertical_scrollbar(&self.history.catalog.scroll)
                .into_any_element()
        } else {
            list.overflow_y_scrollbar().into_any_element()
        };
        let board = surface()
            .relative()
            .occlude()
            .w(w)
            .h(h)
            .rounded(px(20.))
            .shadow(depth(4))
            .children(self.shell.hit_area(20.))
            .p(px(if wide { 20. } else { 14. }))
            .gap(px(14.))
            .child(head.flex_shrink_0())
            .child(tabs.flex_shrink_0())
            .child(toolbar.h(px(32.)).flex_shrink_0())
            .child(list);
        fill_box()
            .absolute()
            .inset_0()
            .occlude()
            .when(self.shell.desktop.is_none(), |d| d.bg(rgba(0x13234555)))
            .child(board)
    }

    fn shortcuts(&self, wide: bool, cx: &Context<Self>) -> (Div, Div) {
        let items = &self.history.workbench;
        let bar = row()
            .gap(px(8.))
            .child(
                text("点选打开面板，用「…」调整顺序", 12.5, MUTED)
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            )
            .child(
                self.command(
                    button("add-shortcut", "plus", "从历史添加", Button::Soft)
                        .h(px(31.))
                        .px(px(10.)),
                    Cmd::Board(Tab::History),
                    cx,
                ),
            );
        let mut body = column().gap(px(10.));
        if items.is_empty() {
            body = body.child(empty(
                "bookmark-plus",
                "收藏常用面板",
                "从历史中添加，保留原来的字段和数据记录。",
            ));
        }
        let cols = if wide { 2 } else { 1 };
        for (index, pair) in items.chunks(cols).enumerate() {
            let mut line = row().gap(px(10.));
            for (i, p) in pair.iter().enumerate() {
                let active = self.history.id() == Some(&p.id);
                let (accent, tint) = [
                    (BLUE, BLUE_BG),
                    (GREEN, 0xe3f7f1),
                    (VIOLET, 0xf2efff),
                    (AMBER, 0xfff3dc),
                ][(index * cols + i) % 4];
                let card = column()
                    .id(format!("shortcut-{}", p.id))
                    .flex_1()
                    .rounded(px(14.))
                    .border_1()
                    .bg(rgb(if active { 0xf7faff } else { WHITE }))
                    .border_color(rgb(if active { 0xb7ccfa } else { LINE }))
                    .cursor_pointer()
                    .hover(|d| d.border_color(rgb(0xb4c8f9)).bg(rgb(0xf6f9ff)))
                    .gap(px(7.))
                    .p(px(13.))
                    .child(
                        row()
                            .gap(px(7.))
                            .child(
                                fill_box()
                                    .size(px(28.))
                                    .flex_shrink_0()
                                    .rounded(px(8.))
                                    .bg(rgb(tint))
                                    .child(icon("bookmark", 15., accent)),
                            )
                            .child(
                                text(p.group.clone(), 12., MUTED)
                                    .flex_1()
                                    .min_w_0()
                                    .truncate(),
                            )
                            .child(
                                self.command(
                                    self.hint(
                                        button(
                                            format!("shortcut-more-{}", p.id),
                                            "ellipsis",
                                            "",
                                            Button::Subtle,
                                        )
                                        .size(px(26.)),
                                        "快捷入口操作",
                                    ),
                                    Cmd::PanelMenu(p.id.clone()),
                                    cx,
                                ),
                            ),
                    )
                    .child(strong(p.title.clone(), 15., INK).truncate())
                    .child(text(p.preview.clone(), 12., MUTED).truncate())
                    .child(
                        row()
                            .justify_between()
                            .child(text(p.time.clone(), 11.5, QUIET))
                            .child(
                                self.command(
                                    button(
                                        format!("shortcut-append-{}", p.id),
                                        "plus",
                                        "追加",
                                        Button::Soft,
                                    )
                                    .px(px(7.))
                                    .h(px(26.))
                                    .text_size(px(12.)),
                                    Cmd::AppendPanel(p.id.clone()),
                                    cx,
                                ),
                            ),
                    );
                line = line.child(self.command(card, Cmd::RestorePanel(p.id.clone()), cx));
            }
            if pair.len() < cols {
                line = line.child(gap());
            }
            body = body.child(line);
        }
        (bar, body)
    }

    fn history_list(&self, wide: bool, cx: &Context<Self>) -> (Div, Div) {
        let h = &self.history;
        let filter = row()
            .id("history-filter")
            .gap(px(7.))
            .rounded(px(8.))
            .bg(rgb(BLUE_BG))
            .cursor_pointer()
            .px(px(10.))
            .h(px(30.))
            .min_w_0()
            .max_w(px(if wide { 178. } else { 126. }))
            .child(icon("folders", 15., BLUE))
            .child(
                strong(
                    h.catalog.filter.as_deref().unwrap_or("全部分组").to_owned(),
                    13.,
                    BLUE,
                )
                .min_w_0()
                .truncate(),
            )
            .child(icon("chevron-down", 14., BLUE));
        let mut bar = row()
            .gap(px(8.))
            .child(self.command(filter, Cmd::FilterMenu, cx));
        if let Some(input) = &h.catalog.search {
            bar = bar.child(div().flex_1().min_w_0().child(Styled::h(
                Input::new(input).cleanable(true).aria_label("搜索历史"),
                px(32.),
            )));
        }
        if h.catalog.page > 0 || h.catalog.more {
            for (next, enabled) in [(false, h.catalog.page > 0), (true, h.catalog.more)] {
                if wide && next {
                    bar = bar.child(text(format!("第 {} 页", h.catalog.page + 1), 12., MUTED));
                }
                let b = button(
                    if next { "page-right" } else { "page-left" },
                    if next {
                        "chevron-right"
                    } else {
                        "chevron-left"
                    },
                    "",
                    Button::Plain,
                )
                .size(px(28.));
                bar = bar.child(if enabled {
                    self.command(
                        b,
                        Cmd::Browse(if next {
                            h.catalog.page + 1
                        } else {
                            h.catalog.page - 1
                        }),
                        cx,
                    )
                } else {
                    b.opacity(0.4).cursor_default()
                });
            }
        }
        let mut body = column().gap(px(7.));
        if h.catalog.items.is_empty() {
            body = body.child(
                if h.catalog.query.trim().is_empty() && h.catalog.filter.is_none() {
                    empty(
                        "folder-open",
                        "还没有历史",
                        "生成面板后，会自动保存在这里。",
                    )
                } else {
                    empty(
                        "search",
                        "没有匹配的面板",
                        "尝试其他关键词或切换到全部分组。",
                    )
                },
            );
        }
        for p in &h.catalog.items {
            let pinned = h.pinned(&p.id);
            let id = p.id.clone();
            let title = column()
                .id(format!("open-{}", p.id))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |view, e: &MouseDownEvent, _, cx| {
                        view.open_menu(Cmd::PanelMenu(id.clone()), e.position);
                        cx.notify();
                    }),
                )
                .cursor_pointer()
                .flex_1()
                .gap(px(4.))
                .child(strong(p.title.clone(), 14., INK).truncate())
                .child(
                    text(
                        format!("{}  ·  {}   {}", p.group, p.time, p.preview),
                        12.,
                        MUTED,
                    )
                    .truncate(),
                );
            let mut line = item().child(self.command(
                self.hint(title, format!("打开「{}」", p.title)),
                Cmd::RestorePanel(p.id.clone()),
                cx,
            ));
            for (glyph, name, cmd, highlight) in [
                (
                    "pencil",
                    "重命名面板",
                    Cmd::EditPanelName(p.id.clone()),
                    false,
                ),
                ("plus", "追加", Cmd::AppendPanel(p.id.clone()), false),
                ("folder-input", "分组", Cmd::GroupMenu(p.id.clone()), false),
                (
                    if pinned {
                        "bookmark-check"
                    } else {
                        "bookmark-plus"
                    },
                    if pinned {
                        "移除快捷入口"
                    } else {
                        "加入工作台"
                    },
                    Cmd::PinPanel(p.id.clone(), !pinned),
                    pinned,
                ),
                (
                    "trash",
                    "删除面板",
                    Cmd::ConfirmPanelDelete(p.id.clone()),
                    false,
                ),
            ] {
                let label = if wide && matches!(glyph, "plus" | "folder-input") {
                    name
                } else {
                    ""
                };
                let b = button(
                    format!("board-{}-{glyph}", p.id),
                    glyph,
                    label,
                    if highlight {
                        Button::Soft
                    } else {
                        Button::Subtle
                    },
                )
                .h(px(30.))
                .px(px(6.))
                .text_size(px(12.));
                line = line.child(self.command(self.hint(b, name), cmd, cx));
            }
            body = body.child(line);
        }
        (bar, body)
    }

    fn card_list(&self, wide: bool, cx: &Context<Self>) -> (Div, Div) {
        let h = &self.history;
        let mut bar = row().gap(px(6.)).child(
            text(
                format!(
                    "已折叠 {} · 已隐藏 {}",
                    h.layout.folded.len(),
                    h.layout.hidden.len()
                ),
                12.5,
                MUTED,
            )
            .flex_1()
            .min_w_0()
            .truncate(),
        );
        if !self.engine.stream.forest.roots().is_empty() {
            bar = bar.child(
                self.command(
                    self.hint(
                        button(
                            "fold-all",
                            "fold-vertical",
                            if wide { "折叠 / 展开" } else { "折叠" },
                            Button::Soft,
                        )
                        .h(px(29.))
                        .px(px(7.))
                        .gap(px(4.))
                        .child(icon("chevron-down", 13., BLUE)),
                        "批量折叠为标题、摘要或全部展开",
                    ),
                    Cmd::FoldMenu,
                    cx,
                ),
            );
        }
        if !h.layout.hidden.is_empty() {
            bar = bar.child(
                self.command(
                    button("show-all", "eye", "全部显示", Button::Soft)
                        .h(px(29.))
                        .px(px(8.)),
                    Cmd::ShowHiddenCards,
                    cx,
                ),
            );
        }
        if self.shell.desktop.is_some() && !h.layout.floating.is_empty() {
            bar = bar.child(
                self.command(
                    button("dock-all", "panels-top-left", "全部归位", Button::Soft)
                        .h(px(29.))
                        .px(px(8.)),
                    Cmd::DockCards,
                    cx,
                ),
            );
        }
        let mut body = column().gap(px(7.));
        let forest = &self.engine.stream.forest;
        let mut queue: Vec<_> = forest.roots().iter().rev().map(|id| (id, 0)).collect();
        if queue.is_empty() {
            body = body.child(empty(
                "layout-dashboard",
                "当前画布为空",
                "打开历史面板或添加组件后，可以在这里整理卡片。",
            ));
        }
        while let Some((id, level)) = queue.pop() {
            let node = &forest.nodes[id];
            let managed = self.is_card(node);
            queue.extend(
                forest
                    .children(id)
                    .iter()
                    .rev()
                    .map(|key| (key, level + usize::from(managed))),
            );
            if !managed {
                continue;
            }
            let siblings = forest.children(node.parent_id.as_deref().unwrap_or(""));
            let hidden = self.hidden_ancestor(id);
            let floating = self.floating(id);
            let status = if h.layout.hidden.contains(id) {
                "已隐藏"
            } else if hidden {
                "上级已隐藏"
            } else if floating {
                "桌面悬浮"
            } else {
                "自动布局"
            };
            let status = match self.fold(id) {
                Some(storage::CardFold::Title) => format!("{status} · 标题"),
                Some(storage::CardFold::Summary) => format!("{status} · 摘要"),
                None => status.to_owned(),
            };
            let mut line = item().child(
                column()
                    .flex_1()
                    .pl(px(level.min(3) as f32 * 10.))
                    .child(
                        strong(self.card_label(id), 13.5, if hidden { MUTED } else { INK })
                            .truncate(),
                    )
                    .child(text(status, 12., if floating { BLUE } else { MUTED }).truncate()),
            );
            for (glyph, name, cmd, enabled) in [
                (
                    "ellipsis",
                    "选择折叠方式或展开卡片",
                    Cmd::CardMenu(id.clone()),
                    true,
                ),
                (
                    "arrow-up",
                    "前移",
                    Cmd::MoveCard(id.clone(), -1),
                    !floating && siblings.first() != Some(id),
                ),
                (
                    "arrow-down",
                    "后移",
                    Cmd::MoveCard(id.clone(), 1),
                    !floating && siblings.last() != Some(id),
                ),
                (
                    if floating { "panels-top-left" } else { "move" },
                    if floating {
                        "放回原位"
                    } else {
                        "移到桌面"
                    },
                    Cmd::FloatCard(id.clone()),
                    true,
                ),
                (
                    if hidden { "eye" } else { "eye-off" },
                    if hidden { "显示" } else { "隐藏" },
                    Cmd::HideCard(id.clone()),
                    true,
                ),
                ("trash", "删除卡片", Cmd::DeleteCard(id.clone()), true),
            ] {
                if self.shell.desktop.is_none() && matches!(cmd, Cmd::FloatCard(_)) {
                    continue;
                }
                let label = if wide && matches!(cmd, Cmd::HideCard(_)) {
                    name
                } else {
                    ""
                };
                let btn = button(
                    format!("card-{id}-{glyph}"),
                    glyph,
                    label,
                    if hidden && glyph == "eye" {
                        Button::Soft
                    } else {
                        Button::Subtle
                    },
                )
                .px(px(6.))
                .h(px(29.))
                .text_size(px(12.));
                line = line.child(if enabled {
                    self.command(self.hint(btn, name), cmd, cx)
                } else {
                    btn.opacity(0.28).cursor_default()
                });
            }
            body = body.child(line);
        }
        (bar, body)
    }
}

fn empty(glyph: &str, title: &str, caption: &str) -> Div {
    column()
        .items_center()
        .mt(px(44.))
        .gap(px(10.))
        .child(
            fill_box()
                .size(px(56.))
                .rounded(px(17.))
                .bg(rgb(BLUE_BG))
                .child(icon(glyph, 26., BLUE)),
        )
        .child(strong(title.to_owned(), 16., INK))
        .child(text(caption.to_owned(), 12.5, MUTED).text_center())
}

fn item() -> Div {
    row()
        .gap(px(4.))
        .px(px(11.))
        .py(px(10.))
        .rounded(px(11.))
        .border_1()
        .border_color(rgb(LINE))
        .bg(rgb(0xfafbfe))
}
