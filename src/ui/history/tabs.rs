use super::*;
use std::mem;

const RECENTLY_CLOSED: usize = 8;
const TAB_GAP: f32 = 4.;
const TAB_BUTTON: f32 = 30.;
const TAB_HEIGHT: f32 = 34.;

struct Page {
    engine: Engine,
    panel: Option<Current>,
    layout: storage::CanvasLayout,
    config: Option<Provider>,
    file: Option<String>,
    weather: Option<weather::Query>,
    dialog: model::Dialog,
    conversation: conversation::Conversation,
    undo: Option<EditBackup>,
    prompt: String,
    expanded: HashSet<String>,
    inspector: Inspect,
    inspector_open: bool,
    log_open: bool,
    follow: bool,
    stage: ScrollHandle,
    log: ScrollHandle,
    query: String,
}

impl Page {
    fn blank(config: Option<Provider>) -> Box<Self> {
        let mut engine = Engine::default();
        if let Some(provider) = &config {
            engine.clear_for_model(&provider.title());
        } else {
            engine.clear_local();
        }
        Box::new(Self {
            engine,
            panel: None,
            layout: Default::default(),
            config,
            file: None,
            weather: None,
            dialog: Default::default(),
            conversation: Default::default(),
            undo: None,
            prompt: String::new(),
            expanded: Default::default(),
            inspector: Inspect::Text,
            inspector_open: false,
            log_open: true,
            follow: true,
            stage: ScrollHandle::new(),
            log: ScrollHandle::new(),
            query: String::new(),
        })
    }

    fn matches(&self, id: &str) -> bool {
        self.panel.as_ref().is_some_and(|panel| panel.id == id)
    }
}

pub(in crate::ui) struct Tabs {
    open: Vec<Option<Box<Page>>>,
    active: usize,
    closed: Vec<(usize, Box<Page>)>,
    enabled: bool,
    pub(super) history_open: bool,
}

impl Default for Tabs {
    fn default() -> Self {
        Self {
            open: vec![None],
            active: 0,
            closed: Vec::new(),
            enabled: false,
            history_open: false,
        }
    }
}

impl Tabs {
    pub(in crate::ui) fn active(&self) -> usize {
        self.active
    }

    pub(in crate::ui) fn numbered_tab(&self, number: usize) -> Option<usize> {
        if number == 9 {
            Some(self.open.len() - 1)
        } else {
            number
                .checked_sub(1)
                .filter(|index| *index < self.open.len())
        }
    }

    pub(in crate::ui) fn neighbor(&self, backward: bool) -> usize {
        let count = self.open.len();
        if backward {
            (self.active + count - 1) % count
        } else {
            (self.active + 1) % count
        }
    }

    pub(in crate::ui) fn shift(&mut self, right: bool) {
        let destination = if right {
            (self.active + 1).min(self.open.len() - 1)
        } else {
            self.active.saturating_sub(1)
        };
        self.open.swap(destination, self.active);
        self.active = destination;
    }

    pub(super) fn rename(&mut self, id: &str, name: &str) {
        for page in self
            .open
            .iter_mut()
            .flatten()
            .chain(self.closed.iter_mut().map(|entry| &mut entry.1))
        {
            if let Some(panel) = &mut page.panel
                && panel.id == id
            {
                panel.title = name.to_owned();
            }
        }
    }

    fn find(&self, id: &str) -> Option<usize> {
        self.open
            .iter()
            .position(|entry| entry.as_ref().is_some_and(|page| page.matches(id)))
    }
}

impl View {
    pub(in crate::ui) fn browser_tabs_visible(&self) -> bool {
        self.engine.owner != Owner::Mcp && (self.engine.owner == Owner::Model || self.tabs.enabled)
    }

    pub(in crate::ui) fn can_switch_tab(
        &mut self,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.engine.owner == Owner::Mcp || self.modal_open() {
            return false;
        }
        if self.engine.can_stop() || self.history.deleting_now.is_some() {
            self.toast(
                "请等当前操作完成，或按 Esc 停止生成后再切换标签页",
                false,
                win,
                cx,
            );
            return false;
        }
        true
    }

    fn exchange_tab(
        &mut self,
        mut page: Box<Page>,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) -> Box<Page> {
        self.update_history(win, cx);
        self.cli_session = None;
        self.cancel_model = None;
        self.engine.exchange_page(&mut page.engine);
        let panel = mem::replace(&mut page.panel, self.history.current.take());
        let layout = mem::replace(&mut page.layout, mem::take(&mut self.history.layout));
        let query = mem::replace(&mut page.query, mem::take(&mut self.history.record_query));
        self.history.reset(self.engine.revision);
        self.history.current = panel;
        self.history.layout = layout;
        self.history.record_query = query;
        mem::swap(&mut self.config, &mut page.config);
        mem::swap(&mut self.file_text, &mut page.file);
        mem::swap(&mut self.weather, &mut page.weather);
        mem::swap(&mut self.dialog, &mut page.dialog);
        mem::swap(&mut self.conversation, &mut page.conversation);
        mem::swap(&mut self.desktop.inspector, &mut page.inspector_open);
        mem::swap(&mut self.log_open, &mut page.log_open);
        let draft = mem::replace(&mut page.prompt, self.prompt.read(cx).value().to_string());
        let placeholder = if self.config.is_some() {
            "提问或描述你需要的界面…"
        } else {
            LOCAL_HINT
        };
        self.prompt.update(cx, |state, context| {
            state.set_placeholder(placeholder, win, context);
            state.set_value(draft, win, context);
        });
        self.desktop.minimized = false;
        self.desktop.collapsed = false;
        self.desktop.card_drag = None;
        let inspector = mem::replace(&mut page.inspector, self.inspector);
        let follow = mem::replace(&mut page.follow, self.follow);
        let undo = mem::replace(&mut page.undo, self.edit_backup.take());
        let expanded = mem::replace(&mut page.expanded, mem::take(&mut self.expanded_text));
        let stage = mem::replace(
            &mut page.stage,
            mem::replace(&mut self.stage_scroll, ScrollHandle::new()),
        );
        mem::swap(&mut self.log_scroll, &mut page.log);
        self.after_change(win, cx);
        self.stage_scroll = stage;
        self.inspector = inspector;
        self.follow = follow;
        self.edit_backup = undo;
        self.expanded_text = expanded;
        self.refresh_records(win, cx);
        win.focus(&self.prompt.focus_handle(cx), cx);
        page
    }

    pub(in crate::ui) fn select_tab(
        &mut self,
        index: usize,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if index >= self.tabs.open.len() {
            return;
        }
        self.tabs.enabled = true;
        if let Some(page) = self.tabs.open[index].take() {
            let previous = self.exchange_tab(page, win, cx);
            self.tabs.open[self.tabs.active] = Some(previous);
            self.tabs.active = index;
        } else {
            self.history.change += 1;
            self.history.tab = None;
            self.desktop.collapsed = false;
            self.desktop.minimized = false;
            self.log_only = false;
            win.focus(&self.prompt.focus_handle(cx), cx);
        }
    }

    pub(in crate::ui) fn new_tab(&mut self, win: &mut Window, cx: &mut Context<Self>) {
        let index = self.tabs.open.len();
        self.tabs.open.push(Some(Page::blank(self.config.clone())));
        self.select_tab(index, win, cx);
        self.prepare_cli();
    }

    pub(in crate::ui) fn close_tab(
        &mut self,
        index: usize,
        remember: bool,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if index >= self.tabs.open.len() {
            return;
        }
        if self.tabs.open.len() == 1 {
            self.tabs.open.push(Some(Page::blank(self.config.clone())));
        }
        if index == self.tabs.active {
            let next = if index + 1 < self.tabs.open.len() {
                index + 1
            } else {
                index - 1
            };
            self.select_tab(next, win, cx);
        }
        let closed = self.tabs.open.remove(index);
        if index < self.tabs.active {
            self.tabs.active -= 1;
        }
        if remember && let Some(page) = closed {
            self.tabs.closed.push((index, page));
            if self.tabs.closed.len() > RECENTLY_CLOSED {
                self.tabs.closed.remove(0);
            }
        }
    }

    fn restore_closed_tab(&mut self, position: usize, win: &mut Window, cx: &mut Context<Self>) {
        let (original, page) = self.tabs.closed.remove(position);
        if self.tabs.open.len() == 1 && self.unused_tab(cx) {
            self.exchange_tab(page, win, cx);
            return;
        }
        let index = original.min(self.tabs.open.len());
        self.tabs.open.insert(index, Some(page));
        if index <= self.tabs.active {
            self.tabs.active += 1;
        }
        self.select_tab(index, win, cx);
    }

    pub(in crate::ui) fn reopen_tab(&mut self, win: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.tabs.closed.len().checked_sub(1) {
            self.restore_closed_tab(index, win, cx);
        } else {
            self.toast(
                "本次还没有关闭过标签页，可从历史中找回已保存页面",
                true,
                win,
                cx,
            );
        }
    }

    fn unused_tab(&self, cx: &Context<Self>) -> bool {
        self.history.current.is_none()
            && self.engine.state == State::Ready
            && self.engine.stream.forest.nodes.is_empty()
            && self.prompt.read(cx).value().is_empty()
    }

    pub(super) fn existing_tab(
        &mut self,
        id: &str,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(index) = self.tabs.find(id) {
            self.select_tab(index, win, cx);
        } else if let Some(index) = self
            .tabs
            .closed
            .iter()
            .position(|entry| entry.1.matches(id))
        {
            self.restore_closed_tab(index, win, cx);
        } else {
            return false;
        }
        true
    }

    pub(super) fn open_history_tab(&mut self, win: &mut Window, cx: &mut Context<Self>) {
        if !self.unused_tab(cx) && self.browser_tabs_visible() {
            let previous = self.exchange_tab(Page::blank(self.config.clone()), win, cx);
            self.tabs.open[self.tabs.active] = Some(previous);
            self.tabs.active = self.tabs.open.len();
            self.tabs.open.push(None);
            self.tabs.enabled = true;
        }
    }

    pub(super) fn forget_tab(&mut self, id: &str, win: &mut Window, cx: &mut Context<Self>) {
        self.tabs.closed.retain(|entry| !entry.1.matches(id));
        if let Some(index) = self.tabs.find(id) {
            self.close_tab(index, false, win, cx);
        } else if self.history.id() == Some(id)
            && self.tabs.open.len() > 1
            && !self.engine.can_stop()
        {
            self.close_tab(self.tabs.active, false, win, cx);
        }
    }
}

fn visible_tabs(width: f32, count: usize, active: usize) -> (std::ops::Range<usize>, f32) {
    let room = (width - 2. * (TAB_BUTTON + TAB_GAP)).max(0.);
    let capacity = (((room + TAB_GAP) / (122. + TAB_GAP)).floor() as usize).clamp(1, count);
    let start = active.saturating_sub(capacity / 2).min(count - capacity);
    let size = ((room + TAB_GAP) / capacity as f32 - TAB_GAP).clamp(0., 218.);
    (start..start + capacity, size)
}

impl View {
    fn tab_content(&self, index: usize) -> (Option<&Current>, &Engine) {
        match &self.tabs.open[index] {
            Some(page) => (page.panel.as_ref(), &page.engine),
            None => (self.history.current.as_ref(), &self.engine),
        }
    }

    fn tab_title(&self, index: usize) -> String {
        let (panel, engine) = self.tab_content(index);
        if let Some(panel) = panel {
            panel.title.clone()
        } else if engine.can_stop() {
            "正在生成…".to_owned()
        } else if !engine.stream.forest.nodes.is_empty() {
            describe(engine).0
        } else {
            "新标签页".to_owned()
        }
    }

    pub(in crate::ui) fn tab_menu(&self, items: &mut MenuItems) {
        for index in 0..self.tabs.open.len() {
            items.push((
                format!("{}　{}", index + 1, self.tab_title(index)),
                "panels-top-left".into(),
                Cmd::SelectTab(index),
                index == self.tabs.active,
            ));
        }
        items.push((
            "新标签页　Ctrl + Shift + N".into(),
            "plus".into(),
            Cmd::NewConversation,
            false,
        ));
        if self.tabs.active > 0 {
            items.push((
                "当前标签左移".into(),
                "chevron-left".into(),
                Cmd::ShiftTab(false),
                false,
            ));
        }
        if self.tabs.active + 1 < self.tabs.open.len() {
            items.push((
                "当前标签右移".into(),
                "chevron-right".into(),
                Cmd::ShiftTab(true),
                false,
            ));
        }
        items.push((
            "关闭当前标签　Ctrl + W".into(),
            "x".into(),
            Cmd::CloseTab(self.tabs.active),
            false,
        ));
        if !self.tabs.closed.is_empty() {
            items.push((
                "恢复关闭页　Ctrl + Shift + T".into(),
                "rotate-ccw".into(),
                Cmd::ReopenTab,
                false,
            ));
        }
        items.push((
            "全部历史　Ctrl + Shift + H".into(),
            "rotate-ccw-clock".into(),
            Cmd::Board(Tab::History),
            false,
        ));
    }

    pub(in crate::ui) fn tab_strip(&self, width: f32, cx: &Context<Self>) -> Div {
        let (indices, size) = visible_tabs(width, self.tabs.open.len(), self.tabs.active);
        let mut strip = row()
            .w(px(width))
            .h(px(TAB_HEIGHT))
            .flex_shrink_0()
            .gap(px(TAB_GAP));
        if self.shell.desktop.is_some() {
            strip = strip.justify_center();
        }
        for index in indices {
            let active = self.tabs.active == index;
            let title = self.tab_title(index);
            let close = row()
                .id(("tab-close", index))
                .justify_center()
                .w(px(22.))
                .h(px(22.))
                .flex_shrink_0()
                .rounded(px(6.))
                .hover(|style| style.bg(rgb(0xdbe5fa)))
                .child(icon("x", 13., MUTED));
            let item = row()
                .id(("page-tab", index))
                .relative()
                .flex_shrink_0()
                .w(px(size))
                .h_full()
                .pl(px(10.))
                .pr(px(5.))
                .gap(px(6.))
                .rounded(px(10.))
                .border_1()
                .border_color(rgb(if active { BLUE } else { LINE }))
                .bg(rgb(if active { WHITE } else { 0xeff3f9 }))
                .cursor_pointer()
                .hover(|style| style.bg(rgb(0xeaf1ff)))
                .children(self.shell.hit_area(10.))
                .when(size >= 112., |item| {
                    item.child(dot(if active { BLUE } else { QUIET }))
                })
                .child(
                    strong(title.clone(), 12.5, if active { BLUE } else { INK })
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                )
                .child(self.command(
                    self.hint(close, "关闭标签，保留历史 · Ctrl + W"),
                    Cmd::CloseTab(index),
                    cx,
                ))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |view, event: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        if index < view.tabs.open.len() {
                            let command = view
                                .tab_content(index)
                                .0
                                .map_or(Cmd::TabList, |panel| Cmd::PanelMenu(panel.id.clone()));
                            view.open_menu(command, event.position);
                            cx.notify();
                        }
                    }),
                )
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |view, event: &MouseDownEvent, win, cx| {
                        cx.stop_propagation();
                        view.go(Cmd::CloseTab(index), event.position, win, cx);
                    }),
                );
            strip = strip.child(self.command(self.hint(item, title), Cmd::SelectTab(index), cx));
        }
        for (id, glyph, label, command) in [
            (
                "new-page-tab",
                "plus",
                "新标签页 · Ctrl + Shift + N".to_owned(),
                Cmd::NewConversation,
            ),
            (
                "all-page-tabs",
                "chevron-down",
                format!("所有标签页 · {} 个，支持移动和恢复", self.tabs.open.len()),
                Cmd::TabList,
            ),
        ] {
            let control = button(id, glyph, "", Button::Subtle)
                .relative()
                .w(px(TAB_BUTTON))
                .h(px(TAB_BUTTON))
                .rounded(px(9.))
                .bg(rgb(WHITE))
                .border_color(rgb(LINE))
                .children(self.shell.hit_area(9.));
            strip = strip.child(self.command(self.hint(control, label), command, cx));
        }
        strip
    }
}

#[cfg(test)]
mod tests {
    use super::{TAB_BUTTON, TAB_GAP, visible_tabs};

    #[test]
    fn tab_strip_keeps_active_page_and_both_controls_visible() {
        for width in [184., 256., 370., 646., 1024., 1780.] {
            for total in 1..=40 {
                for active in 0..total {
                    let (range, size) = visible_tabs(width, total, active);
                    assert!(range.contains(&active));
                    assert!(range.end <= total);
                    assert!(
                        (size + TAB_GAP) * range.len() as f32 + TAB_GAP + 2. * TAB_BUTTON
                            <= width + 0.01
                    );
                }
            }
        }
    }
}
