//! A short row next to the prompt. Only visible controls participate in the
//! native window region, including when only one card is on the last page.
use super::*;

const GAP: f32 = 6.;
const KEY: &str = "history_shelf";
const RECENT: usize = 8;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(in crate::ui) enum Mode {
    #[default]
    Tabs,
    Details,
    Stack,
}

#[derive(Default, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(super) struct Preferences {
    mode: Mode,
    hidden: bool,
    workspace_open: bool,
}

pub(in crate::ui) struct ShelfLayout {
    width: f32,
    pub(in crate::ui) height: f32,
    pub(super) capacity: usize,
    controls: f32,
    navigation: f32,
}

impl ShelfLayout {
    fn new(width: f32, mode: Mode) -> Self {
        let controls = if width < 370. { 62. } else { 96. };
        let navigation = if width < 370. { 56. } else { 86. };
        let room = width - controls - navigation - GAP;
        let (height, capacity) = match mode {
            Mode::Tabs => (34., (room / (144. + GAP)).floor().max(1.) as usize),
            Mode::Details => (54., (room / (196. + GAP)).floor().max(1.) as usize),
            Mode::Stack => (32., RECENT),
        };
        Self {
            width,
            height,
            capacity,
            controls,
            navigation,
        }
    }

    fn card_width(&self, paged: bool, count: usize) -> f32 {
        let room = self.width - self.controls - if paged { self.navigation + GAP } else { 0. };
        let slots = if paged { self.capacity } else { count.max(1) };
        (room / slots as f32 - GAP).clamp(1., if self.height > 34. { 256. } else { 208. })
    }
}

impl View {
    pub(super) fn load_shelf(&self, win: &Window, cx: &mut Context<Self>) {
        if self.engine.owner == Owner::Mcp {
            return;
        }
        let Some(store) = &self.history.store else {
            return;
        };
        let result = store.preference(KEY);
        cx.spawn_in(win, async move |view, cx| {
            if let Ok(Some(raw)) = result.recv().await
                && let Ok(prefs) = serde_json::from_str::<Preferences>(&raw)
            {
                let _ = view.update(cx, |view, cx| {
                    if !view.history.shelf_changed {
                        view.history.shelf = prefs;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    pub(in crate::ui) fn shelf_layout(&self, win: &Window) -> ShelfLayout {
        let width = if self.shell.desktop.is_some() {
            desktop::dock_width(win)
        } else {
            (self.stage_width(win) - 32.)
                .max(0.)
                .min(desktop::dock_width(win))
        };
        ShelfLayout::new(width, self.history.shelf.mode)
    }

    pub(in crate::ui) fn has_history(&self) -> bool {
        self.engine.owner != Owner::Mcp
            && !self.history.cards.is_empty()
            && if self.shell.desktop.is_some() {
                !self.desktop.collapsed
                    && !self.history.shelf.hidden
                    && (!self.browser_tabs_visible() || self.tabs.history_open)
            } else {
                self.history.shelf.workspace_open
            }
    }

    pub(in crate::ui) fn toggle_history(&mut self, win: &Window, cx: &mut Context<Self>) {
        if self.history.cards.is_empty() {
            self.toast("生成第一张面板后，可在这里找回", true, win, cx);
        }
        let mode = (!self.has_history()).then_some(self.history.shelf.mode);
        self.set_history_mode(mode, win, cx);
    }

    pub(in crate::ui) fn set_history_mode(
        &mut self,
        mode: Option<Mode>,
        win: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.engine.owner == Owner::Mcp {
            return;
        }
        let h = &mut self.history;
        let old_mode = h.shelf.mode;
        if let Some(mode) = mode {
            h.shelf.mode = mode;
            self.desktop.collapsed = false;
            self.log_only = false;
        }
        if self.shell.desktop.is_some() {
            h.shelf.hidden = mode.is_none();
            self.tabs.history_open = mode.is_some();
        } else {
            h.shelf.workspace_open = mode.is_some();
        }
        h.shelf_changed = true;
        if let Some(store) = &h.store
            && let Ok(json) = serde_json::to_string(&h.shelf)
        {
            store.set_preference(KEY, json);
        }
        if mode.is_some() {
            let offset = if old_mode == Mode::Stack || mode == Some(Mode::Stack) {
                0
            } else {
                h.page * h.capacity
            };
            self.load_history(offset / self.shelf_layout(win).capacity, win, cx);
        }
    }

    pub(in crate::ui) fn history_options(&self, items: &mut MenuItems) {
        for (mode, name, glyph) in [
            (Some(Mode::Tabs), "单行标签", "columns-3"),
            (Some(Mode::Details), "详情卡片", "panels-top-left"),
            (Some(Mode::Stack), "叠放为一张", "layers"),
            (None, "收起历史栏　Ctrl + H", "minus"),
        ] {
            let active = self.has_history().then_some(self.history.shelf.mode) == mode;
            items.push((name.into(), glyph.into(), Cmd::HistoryMode(mode), active));
        }
        items.push((
            "搜索和管理历史".into(),
            "folders".into(),
            Cmd::Board(Tab::History),
            false,
        ));
    }

    pub(in crate::ui) fn history_stack(&self, items: &mut MenuItems) {
        for panel in self.history.cards.iter().take(RECENT) {
            let current = self.history.id() == Some(&panel.id);
            items.push((
                panel.title.clone(),
                if self.history.pinned(&panel.id) {
                    "bookmark"
                } else {
                    "panels-top-left"
                }
                .into(),
                Cmd::RestorePanel(panel.id.clone()),
                current,
            ));
        }
        items.push((
            "查看全部历史".into(),
            "folders".into(),
            Cmd::Board(Tab::History),
            false,
        ));
    }

    pub(in crate::ui) fn shelf_context_menu(
        &self,
        item: Stateful<Div>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        item.on_mouse_down(
            MouseButton::Right,
            cx.listener(|view, e: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                view.open_menu(Cmd::HistoryOptions, e.position);
                cx.notify();
            }),
        )
    }

    fn shelf_controls(&self, width: f32, cx: &Context<Self>) -> Div {
        let layout = button(
            "history-layout",
            if width > 62. { "" } else { "layers" },
            if width > 62. { "布局" } else { "" },
            Button::Subtle,
        )
        .h(px(26.))
        .w(px(width - 34.))
        .px(px(2.))
        .gap(px(4.))
        .text_size(px(12.))
        .when(width > 62., |b| b.child(icon("chevron-down", 13., MUTED)));
        row()
            .relative()
            .w(px(width))
            .h(px(32.))
            .flex_shrink_0()
            .justify_center()
            .rounded(px(11.))
            .bg(rgb(WHITE))
            .children(self.shell.hit_area(11.))
            .child(self.command(
                self.hint(layout, "切换标签、详情或叠放"),
                Cmd::HistoryOptions,
                cx,
            ))
            .child(self.command(
                self.hint(
                    button("shelf-hide", "minus", "", Button::Subtle).size(px(26.)),
                    "收起历史栏 · Ctrl + H",
                ),
                Cmd::History,
                cx,
            ))
    }

    fn shelf_nav(&self, width: f32, cx: &Context<Self>) -> Div {
        let page = self.history.page;
        let mut nav = row()
            .relative()
            .w(px(width))
            .h(px(32.))
            .flex_shrink_0()
            .rounded(px(11.))
            .bg(rgb(WHITE))
            .justify_center()
            .children(self.shell.hit_area(11.));
        for (next, enabled) in [(false, page > 0), (true, self.history.more)] {
            if next && width > 56. {
                nav = nav.child(
                    strong((page + 1).to_string(), 11.5, MUTED)
                        .w(px(width - 56.))
                        .truncate()
                        .text_center(),
                );
            }
            let btn = button(
                if next { "older" } else { "newer" },
                if next {
                    "chevron-right"
                } else {
                    "chevron-left"
                },
                "",
                Button::Subtle,
            )
            .size(px(26.));
            nav = nav.child(if enabled {
                self.command(
                    self.hint(
                        btn,
                        if next {
                            "更早的面板"
                        } else {
                            "较新的面板"
                        },
                    ),
                    Cmd::HistoryPage(if next { page + 1 } else { page - 1 }),
                    cx,
                )
            } else {
                btn.opacity(0.32).cursor_default()
            });
        }
        nav
    }
}

impl View {
    fn history_tile(
        &self,
        panel: &storage::Summary,
        width: f32,
        height: f32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let details = self.history.shelf.mode == Mode::Details;
        let current = self.history.id() == Some(&panel.id);
        let toggle = current && self.shell.desktop.is_some();
        let deleting = self.history.deleting.as_ref() == Some(&panel.id);
        let accent = if deleting {
            RED
        } else if current {
            BLUE
        } else {
            MUTED
        };
        let title = if deleting {
            "删除面板及记录？".into()
        } else {
            panel.title.clone()
        };
        let key = panel.id.clone();
        let mut tile = row()
            .id(format!("history-{}", panel.id))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |view, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    view.open_menu(Cmd::PanelMenu(key.clone()), e.position);
                    cx.notify();
                }),
            )
            .relative()
            .flex_shrink_0()
            .w(px(width))
            .h(px(height))
            .pl(px(10.))
            .pr(px(5.))
            .gap(px(4.))
            .rounded(px(11.))
            .border_1()
            .border_color(rgb(if current || deleting { accent } else { LINE }))
            .bg(rgb(if current { BLUE_BG } else { WHITE }))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(0xe5edff)))
            .children(self.shell.hit_area(11.))
            .child(
                column()
                    .flex_1()
                    .gap(px(1.))
                    .child(
                        row()
                            .gap(px(6.))
                            .child(if self.history.pinned(&panel.id) {
                                icon("bookmark", 13., BLUE).into_any_element()
                            } else {
                                dot(accent).into_any_element()
                            })
                            .child(
                                strong(title, 12.5, if current || deleting { accent } else { INK })
                                    .flex_1()
                                    .min_w_0()
                                    .truncate(),
                            ),
                    )
                    .when(details, |d| {
                        let info = if deleting {
                            "再次点右侧确认".into()
                        } else if panel.group == "未分组" {
                            format!("{}  {}", panel.time, panel.preview)
                        } else {
                            format!("{} · {}", panel.group, panel.time)
                        };
                        d.child(text(info, 11.5, MUTED).truncate())
                    }),
            );
        if toggle && width >= 142. {
            tile = tile.child(icon(
                if self.desktop.minimized {
                    "chevron-up"
                } else {
                    "chevron-down"
                },
                14.,
                BLUE,
            ));
        }
        if !deleting {
            tile = tile.child(
                self.command(
                    self.hint(
                        button(
                            format!("history-menu-{}", panel.id),
                            "ellipsis",
                            "",
                            if current {
                                Button::Soft
                            } else {
                                Button::Subtle
                            },
                        )
                        .size(px(24.)),
                        "追加、分组、加入工作台或删除",
                    ),
                    Cmd::PanelMenu(panel.id.clone()),
                    cx,
                ),
            );
        }
        if deleting || (details && !current && width >= 190.) {
            let action = button(
                format!("delete-panel-{}", panel.id),
                if deleting { "check" } else { "x" },
                "",
                if deleting {
                    Button::Warn
                } else {
                    Button::Subtle
                },
            )
            .size(px(24.));
            tile = tile.child(self.command(
                self.hint(
                    action,
                    if deleting {
                        "确认删除"
                    } else {
                        "删除历史面板"
                    },
                ),
                Cmd::DeletePanel(panel.id.clone()),
                cx,
            ));
        }
        let hint = if toggle {
            format!(
                "{} · {}",
                panel.title,
                if self.desktop.minimized {
                    "展开当前面板"
                } else {
                    "收起当前面板"
                }
            )
        } else {
            format!("{}　{}\n{}", panel.title, panel.time, panel.preview)
        };
        self.command(
            self.hint(tile, hint),
            Cmd::TogglePanel(panel.id.clone()),
            cx,
        )
    }

    pub(in crate::ui) fn history_cards(&self, win: &Window, cx: &Context<Self>) -> Option<Div> {
        if !self.has_history() {
            return None;
        }
        let layout = self.shelf_layout(win);
        let history = &self.history;
        let mut strip = row()
            .w(px(layout.width))
            .h(px(layout.height))
            .flex_shrink_0()
            .justify_center()
            .gap(px(GAP));
        if history.shelf.mode == Mode::Stack {
            let count = history
                .groups
                .iter()
                .map(|g| g.1)
                .sum::<usize>()
                .max(history.cards.len());
            let stack = row()
                .id("history-stack")
                .relative()
                .flex_shrink_0()
                .h(px(32.))
                .px(px(11.))
                .gap(px(7.))
                .rounded(px(11.))
                .bg(rgb(WHITE))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(BLUE_BG)))
                .children(self.shell.hit_area(11.))
                .child(icon("layers", 16., BLUE))
                .child(strong(format!("历史 · {count}"), 12.5, INK))
                .child(icon("chevron-up", 13., MUTED));
            strip = strip.child(self.command(
                self.hint(
                    self.shelf_context_menu(stack, cx),
                    "打开最近的面板或查看全部历史",
                ),
                Cmd::HistoryStack,
                cx,
            ));
        } else {
            let paged = history.page > 0 || history.more;
            // Keep navigation in the same place on a short last page.
            if paged {
                strip = strip.justify_end();
            }
            let count = history.cards.len().min(layout.capacity);
            let width = layout.card_width(paged, count);
            for panel in history.cards.iter().take(count) {
                strip = strip.child(self.history_tile(panel, width, layout.height, cx));
            }
            if paged {
                strip = strip.child(self.shelf_nav(layout.navigation, cx));
            }
        }
        Some(strip.child(self.shelf_controls(layout.controls, cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::{GAP, Mode, Preferences, ShelfLayout};

    #[test]
    fn tabs_fit_a_single_row_with_identical_page_controls() {
        assert_eq!(ShelfLayout::new(646., Mode::Tabs).capacity, 3);
        assert_eq!(ShelfLayout::new(646., Mode::Details).capacity, 2);
        for mode in [Mode::Tabs, Mode::Details] {
            for size in 280..=646 {
                let row = ShelfLayout::new(size as f32, mode);
                for paged in [true, false] {
                    for count in 1..=row.capacity {
                        let width = row.card_width(paged, count);
                        let used = (width + GAP) * count as f32
                            + row.controls
                            + if paged { row.navigation + GAP } else { 0. };
                        assert!(width >= 135. && used <= row.width + 0.001);
                        if paged {
                            assert_eq!(width, row.card_width(true, 1));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_hidden_shelf_remembers_its_last_mode() {
        let prefs = serde_json::from_str::<Preferences>("{}").unwrap();
        assert_eq!(prefs.mode, Mode::Tabs);
        assert!(!prefs.hidden && !prefs.workspace_open);
        for mode in [Mode::Tabs, Mode::Details, Mode::Stack] {
            let prefs = Preferences {
                mode,
                hidden: true,
                workspace_open: true,
            };
            let json = serde_json::to_string(&prefs).unwrap();
            let restored: Preferences = serde_json::from_str(&json).unwrap();
            assert_eq!(restored.mode, mode);
            assert!(restored.hidden && restored.workspace_open);
        }
    }
}
