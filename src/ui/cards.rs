//! Card presentation is local to a panel. Dragging never rewrites agent ids.
use super::*;
use storage::{CardFold, Position};
mod folding;

pub(super) struct Drag {
    id: String,
    start: Point<Pixels>,
    offset: Point<Pixels>,
    moved: bool,
}

fn card_width(win: &Window, fold: Option<CardFold>) -> f32 {
    match fold {
        Some(CardFold::Title) => 294.,
        Some(CardFold::Summary) => 392.,
        None => (desktop::width(win) * 0.42).clamp(420., 570.),
    }
    .min(desktop::width(win))
}

fn constrained(x: f32, y: f32, fold: Option<CardFold>, win: &Window) -> Point<Pixels> {
    let viewport = win.viewport_size();
    let min_height = match fold {
        Some(CardFold::Title) => 48.,
        Some(CardFold::Summary) => 78.,
        None => 150.,
    };
    point(
        px(x.clamp(
            8.,
            (f32::from(viewport.width) - card_width(win, fold) - 8.).max(8.),
        )),
        px(y.clamp(8., (f32::from(viewport.height) - min_height).max(8.))),
    )
}

impl View {
    pub(super) fn card_label(&self, id: &str) -> String {
        let Some(node) = self.engine.stream.forest.nodes.get(id) else {
            return "卡片".into();
        };
        ["title", "label", "text", "message", "name"]
            .iter()
            .map(|key| node.text(key).trim())
            .find(|s| !s.is_empty())
            .or_else(|| {
                CATALOG
                    .iter()
                    .find(|t| t.kind == node.kind)
                    .map(|t| t.name.as_str())
            })
            .unwrap_or(id)
            .chars()
            .take(65)
            .collect::<String>()
            .replace(['\r', '\n'], " ")
    }

    pub(super) fn is_card(&self, n: &Node) -> bool {
        n.parent_id.is_none()
            || matches!(n.kind, Kind::Card | Kind::Metric)
            || n.parent_id
                .as_ref()
                .and_then(|parent| self.engine.stream.forest.nodes.get(parent))
                .is_some_and(|p| p.parent_id.is_none() && p.kind == Kind::Row)
    }

    pub(super) fn floating(&self, id: &str) -> bool {
        self.shell.desktop.is_some() && self.history.layout.floating.iter().any(|p| p.id == id)
    }

    pub(super) fn in_flow(&self, id: &str) -> bool {
        !self.history.layout.hidden.contains(id) && !self.floating(id)
    }

    pub(super) fn hidden_ancestor(&self, id: &str) -> bool {
        let mut current = Some(id);
        while let Some(key) = current {
            if self.history.layout.hidden.contains(key) {
                return true;
            }
            current = self
                .engine
                .stream
                .forest
                .nodes
                .get(key)
                .and_then(|n| n.parent_id.as_deref());
        }
        false
    }

    pub(super) fn manage_card(&mut self, cmd: Cmd, win: &mut Window, cx: &mut Context<Self>) {
        let reordered = matches!(cmd, Cmd::MoveCard(..));
        let reveal = match &cmd {
            Cmd::HideCard(id) | Cmd::FloatCard(id) => self.hidden_ancestor(id),
            _ => false,
        };
        if let Cmd::FoldCard(id, mode) = &cmd {
            if !self
                .engine
                .stream
                .forest
                .nodes
                .get(id)
                .is_some_and(|n| self.is_card(n))
            {
                return;
            }
            if let Some(mode) = mode {
                self.history.layout.folded.insert(id.clone(), *mode);
                win.focus(&self.focus, cx);
            } else {
                self.history.layout.folded.remove(id);
            }
            self.desktop.minimized = false;
            self.save_layout(win, cx);
            return;
        }
        if let Cmd::FoldCards(mode) = &cmd {
            if let Some(mode) = mode {
                // Fold the displayed outer cards and detached windows once.
                // Leave nested preferences intact for when their parent opens.
                let ids: Vec<_> = self
                    .engine
                    .stream
                    .forest
                    .roots()
                    .iter()
                    .map(String::as_str)
                    .chain(
                        self.history
                            .layout
                            .floating
                            .iter()
                            .filter(|_| self.shell.desktop.is_some())
                            .map(|p| p.id.as_str()),
                    )
                    .filter(|id| !self.hidden_ancestor(id))
                    .map(|id| (id.to_owned(), *mode))
                    .collect();
                self.history.layout.folded.extend(ids);
            } else {
                self.history.layout.folded.clear();
            }
            self.desktop.minimized = false;
            self.history.tab = None;
            win.focus(&self.focus, cx);
            self.save_layout(win, cx);
            return;
        }
        let layout = &mut self.history.layout;
        // Revealing a nested card must also reveal its parent chain. Keep
        // unrelated siblings and their individual visibility unchanged.
        if reveal && let Cmd::HideCard(id) | Cmd::FloatCard(id) = &cmd {
            let mut key = Some(id.as_str());
            while let Some(current) = key {
                layout.hidden.remove(current);
                key = self
                    .engine
                    .stream
                    .forest
                    .nodes
                    .get(current)
                    .and_then(|n| n.parent_id.as_deref());
            }
            self.desktop.minimized = false;
        }
        match cmd {
            Cmd::MoveCard(id, delta) => {
                if let Err(error) = self.engine.move_card(&id, delta) {
                    self.engine.report(error, false);
                    return;
                }
                layout.floating.retain(|p| p.id != id);
            }
            Cmd::HideCard(id) => {
                if !reveal {
                    layout.hidden.insert(id);
                    win.focus(&self.focus, cx);
                }
            }
            Cmd::ShowHiddenCards => {
                layout.hidden.clear();
                self.desktop.minimized = false;
            }
            Cmd::FloatCard(id) => {
                if layout.floating.iter().any(|p| p.id == id) {
                    layout.floating.retain(|p| p.id != id);
                } else {
                    let offset = 24. * (layout.floating.len() % 8) as f32;
                    layout.floating.push(Position {
                        id,
                        x: 28. + offset,
                        y: 96. + offset,
                    });
                }
                self.desktop.minimized = false;
                self.history.tab = None;
            }
            Cmd::DockCards => layout.floating.clear(),
            _ => return,
        }
        if reordered {
            self.history.dirty();
        } else {
            self.save_layout(win, cx);
        }
    }

    pub(super) fn remove_card(&mut self, id: &str) {
        match self.engine.delete_node(id) {
            Ok(()) => {
                self.required = convo::actions::required_bindings(&self.engine.stream.forest);
                self.history.clean_layout(&self.engine.stream);
                self.history.dirty();
                self.inputs.retain(|key, _| {
                    key.split_once('\n')
                        .is_some_and(|(id, _)| self.engine.stream.forest.nodes.contains_key(id))
                });
                self.selected_mark = None;
                self.engine
                    .report("已删除卡片，已保存的数据记录仍保留", true);
            }
            Err(error) => self.engine.report(error, false),
        }
    }

    fn drag_handle(
        &self,
        id: &str,
        pos: Option<Point<Pixels>>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let key = id.to_owned();
        let handle = row()
            .id(format!("grip-{id}"))
            .h(px(if pos.is_some() { 34. } else { 23. }))
            .flex_shrink_0()
            .rounded(px(6.))
            .gap(px(7.))
            .px(px(4.))
            .cursor_grab()
            .hover(|d| d.bg(rgb(0xe5edff)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, e: &MouseDownEvent, win, cx| {
                    cx.stop_propagation();
                    let offset = pos.map(|p| e.position - p).unwrap_or_else(|| {
                        point(px(card_width(win, view.fold(&key)) * 0.5), px(17.))
                    });
                    view.desktop.card_drag = Some(Drag {
                        id: key.clone(),
                        start: e.position,
                        offset,
                        moved: false,
                    });
                    if let Some(idx) = view
                        .history
                        .layout
                        .floating
                        .iter()
                        .position(|p| p.id == key)
                        && idx + 1 != view.history.layout.floating.len()
                    {
                        let top = view.history.layout.floating.remove(idx);
                        view.history.layout.floating.push(top);
                        if let Some(drag) = &mut view.desktop.card_drag {
                            drag.moved = true;
                        }
                        cx.notify();
                    }
                }),
            )
            .child(icon("grip-vertical", 15., MUTED))
            .when(pos.is_some(), |d| {
                d.flex_1()
                    .min_w_0()
                    .child(strong(self.card_label(id), 12.5, INK).truncate())
            });
        self.hint(handle, "拖动到桌面任意位置")
    }

    pub(super) fn drag_card(
        &mut self,
        event: &MouseMoveEvent,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = &mut self.desktop.card_drag else {
            return;
        };
        if !event.dragging() {
            self.end_card_drag(win, cx);
            return;
        }
        let distance = event.position - drag.start;
        if !drag.moved && f32::from(distance.x).abs() + f32::from(distance.y).abs() < 5. {
            return;
        }
        let target = event.position - drag.offset;
        let fold = self.history.layout.folded.get(&drag.id).copied();
        let pt = constrained(target.x.into(), target.y.into(), fold, win);
        let pos = Position {
            id: drag.id.clone(),
            x: pt.x.into(),
            y: pt.y.into(),
        };
        drag.moved = true;
        self.history.layout.floating.retain(|p| p.id != drag.id);
        self.history.layout.floating.push(pos);
        cx.notify();
    }

    pub(super) fn end_card_drag(&mut self, win: &Window, cx: &mut Context<Self>) {
        if self.desktop.card_drag.take().is_some_and(|drag| drag.moved) {
            self.save_layout(win, cx);
            cx.notify();
        }
    }

    pub(super) fn card_tools(&self, id: &str, cx: &Context<Self>) -> Div {
        row()
            .flex_shrink_0()
            .gap(px(2.))
            .child(self.fold_button(id, cx))
            .when(self.shell.desktop.is_some(), |r| {
                r.child(self.drag_handle(id, None, cx))
            })
            .child(self.command(
                self.hint(
                    button(format!("options-{id}"), "ellipsis", "", Button::Subtle).size(px(23.)),
                    "折叠为摘要、移动、隐藏或删除卡片",
                ),
                Cmd::CardMenu(id.to_owned()),
                cx,
            ))
    }

    pub(super) fn floating_cards(
        &mut self,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut cards = Vec::new();
        if self.desktop.collapsed || self.desktop.minimized {
            return cards;
        }
        for Position { id, x, y } in self.history.layout.floating.clone() {
            if self.hidden_ancestor(&id) {
                continue;
            }
            let fold = self.fold(&id);
            let width = card_width(win, fold);
            let pos = constrained(x, y, fold, win);
            let mut head = row()
                .px(px(6.))
                .h(px(38.))
                .gap(px(4.))
                .flex_shrink_0()
                .bg(rgb(0xf3f6fe))
                .when(fold != Some(CardFold::Title), |bar| {
                    bar.border_b_1().border_color(rgb(LINE))
                })
                .child(self.drag_handle(&id, Some(pos), cx));
            let mut actions = row().gap(px(4.)).child(self.fold_button(&id, cx));
            for (glyph, hint_text, cmd) in [
                ("panels-top-left", "放回原位", Cmd::FloatCard(id.clone())),
                ("eye-off", "隐藏卡片", Cmd::HideCard(id.clone())),
                ("ellipsis", "卡片菜单", Cmd::CardMenu(id.clone())),
            ] {
                actions = actions.child(
                    self.command(
                        self.hint(
                            button(format!("float-{id}-{glyph}"), glyph, "", Button::Subtle)
                                .size(px(26.)),
                            hint_text,
                        ),
                        cmd,
                        cx,
                    ),
                );
            }
            let mut body = None;
            let mut footer = None;
            if let Some(mode) = fold {
                head = head.child(actions);
                if mode == CardFold::Summary {
                    let line = row()
                        .id(format!("summary-{id}"))
                        .cursor_pointer()
                        .w_full()
                        .h(px(29.))
                        .px(px(11.))
                        .child(
                            text(self.card_summary(&id), 12., MUTED)
                                .flex_1()
                                .min_w_0()
                                .truncate(),
                        );
                    body = Some(
                        self.command(line, Cmd::FoldCard(id.clone(), None), cx)
                            .into_any_element(),
                    );
                }
            } else {
                let Some(content) = self.render_node(&id, width - 26., win, cx) else {
                    continue;
                };
                body = Some(
                    column()
                        .id(format!("scroll-{id}"))
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(div().w_full().p(px(12.)).flex_shrink_0().child(content))
                        .overflow_y_scrollbar()
                        .into_any_element(),
                );
                footer = Some(
                    row()
                        .h(px(32.))
                        .flex_shrink_0()
                        .justify_end()
                        .px(px(7.))
                        .border_t_1()
                        .border_color(rgb(LINE))
                        .child(actions),
                );
            }
            cards.push(
                surface()
                    .absolute()
                    .left(pos.x)
                    .top(pos.y)
                    .w(px(width))
                    .max_h(win.viewport_size().height - pos.y - px(8.))
                    .overflow_hidden()
                    .occlude()
                    .border_color(rgb(0xb9cbf8))
                    .children(self.shell.hit_area(14.))
                    .child(head)
                    .children(body)
                    .children(footer)
                    .into_any_element(),
            );
        }
        cards
    }

    pub(super) fn card_menu(&self, id: &str, items: &mut MenuItems) {
        let forest = &self.engine.stream.forest;
        let Some(node) = forest.nodes.get(id) else {
            return;
        };
        self.card_fold_options(id, items);
        let siblings = forest.children(node.parent_id.as_deref().unwrap_or(""));
        let floating = self.floating(id);
        if self.shell.desktop.is_some() {
            items.push((
                if floating {
                    "放回自动布局"
                } else {
                    "移到桌面"
                }
                .into(),
                "move".into(),
                Cmd::FloatCard(id.into()),
                false,
            ));
        }
        if !floating {
            for (delta, glyph, name) in
                [(-1, "arrow-up", "前移一位"), (1, "arrow-down", "后移一位")]
            {
                let edge = if delta < 0 {
                    siblings.first()
                } else {
                    siblings.last()
                };
                if edge.is_some_and(|s| s != id) {
                    items.push((
                        name.into(),
                        glyph.into(),
                        Cmd::MoveCard(id.into(), delta),
                        false,
                    ));
                }
            }
        }
        let hidden = self.history.layout.hidden.contains(id);
        items.push((
            if hidden {
                "显示卡片"
            } else {
                "隐藏卡片"
            }
            .into(),
            if hidden { "eye" } else { "eye-off" }.into(),
            Cmd::HideCard(id.into()),
            false,
        ));
        items.push((
            "管理所有卡片".into(),
            "layout-list".into(),
            Cmd::Board(history::Tab::Cards),
            false,
        ));
        items.push((
            "删除卡片…".into(),
            "trash".into(),
            Cmd::DeleteCard(id.into()),
            false,
        ));
    }
}
