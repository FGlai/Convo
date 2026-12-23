//! A modal keeps all calendar hit targets inside the desktop overlay, including
//! dates that would otherwise extend outside a floating card.
use super::*;
use gpui_kit::{
    base::FocusTrapElement,
    component::{
        calendar::{Calendar, CalendarState},
        time_field::{TimeField, TimeFieldState},
    },
};

pub(super) struct Editor {
    id: String,
    path: String,
    label: String,
    date: Entity<CalendarState>,
    time: Option<Entity<TimeFieldState>>,
}

impl View {
    pub(super) fn open_calendar(&mut self, id: &str, win: &mut Window, cx: &mut Context<Self>) {
        let Some(node) = self.engine.stream.forest.nodes.get(id) else {
            return;
        };
        let Some(path) = node.bind() else { return };
        let value = self
            .engine
            .stream
            .model
            .get(&path)
            .as_str()
            .unwrap_or_default();
        let (day, clock) = value.split_once(' ').unwrap_or((value, ""));
        let now = jiff::ZonedDateTime::now();
        let date = cx.new(|cx| {
            let mut state = CalendarState::new(win, cx);
            state.set_date(day.parse().unwrap_or_else(|_| now.date()), win, cx);
            state
        });
        let time = (node.text("inputType") == "datetime").then(|| {
            cx.new(|cx| {
                let mut state = TimeFieldState::new(win, cx);
                state.set_time(clock.parse().unwrap_or_else(|_| now.time()), win, cx);
                state
            })
        });
        self.calendar = Some(Editor {
            id: id.into(),
            path: path.into_owned(),
            label: node.label("label"),
            date,
            time,
        });
        win.focus(&self.modal_focus, cx);
    }

    pub(super) fn apply_date(&mut self, clear: bool, win: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.calendar.take() else {
            return;
        };
        win.focus(&self.focus, cx);
        let Some(field) = self.engine.stream.forest.nodes.get(&editor.id) else {
            return;
        };
        if field.bind().as_deref() != Some(&editor.path)
            || field.text("inputType")
                != if editor.time.is_some() {
                    "datetime"
                } else {
                    "date"
                }
        {
            return;
        }
        let mut value = String::new();
        if !clear {
            let Some(day) = editor.date.read(cx).date().start() else {
                return;
            };
            value = day.to_string();
            if let Some(time) = editor.time {
                value.push_str(&time.read(cx).time().strftime(" %H:%M").to_string());
            }
        }
        self.set_field(&editor.path, json!(value));
    }

    pub(super) fn calendar_picker(&self, win: &Window, cx: &Context<Self>) -> impl IntoElement {
        let editor = self.calendar.as_ref().expect("open calendar");
        let card = surface()
            .id("calendar-editor")
            .track_focus(&self.modal_focus)
            .tab_stop(false)
            .focus_trap("calendar-trap", &self.modal_focus)
            .relative()
            .w(px(356.))
            .max_h(win.viewport_size().height - px(24.))
            .p(px(16.))
            .gap(px(10.))
            .rounded(px(17.))
            .children(self.shell.hit_area(17.))
            .shadow(depth(4))
            .occlude()
            .child(
                row()
                    .gap(px(9.))
                    .child(icon("calendar", 18., BLUE))
                    .child(strong(editor.label.clone(), 16., INK).truncate().flex_1())
                    .child(self.command(
                        button("close-calendar", "x", "", Button::Subtle),
                        Cmd::Dismiss,
                        cx,
                    )),
            )
            .child(
                column()
                    .id("calendar-days")
                    .min_h_0()
                    .overflow_y_scroll()
                    .items_center()
                    .child(Calendar::new(&editor.date)),
            )
            .when_some(editor.time.as_ref(), |card, time| {
                card.child(
                    row()
                        .justify_between()
                        .child(text("时间（24 小时制）", 13., MUTED))
                        .child(TimeField::new(time)),
                )
            })
            .child(
                row()
                    .gap(px(8.))
                    .child(self.command(
                        button("clear-calendar", "", "清空", Button::Subtle),
                        Cmd::ApplyDate(true),
                        cx,
                    ))
                    .child(gap())
                    .child(self.command(
                        button("cancel-calendar", "", "取消", Button::Plain),
                        Cmd::Dismiss,
                        cx,
                    ))
                    .child(self.command(
                        button("apply-calendar", "check", "确定", Button::Primary),
                        Cmd::ApplyDate(false),
                        cx,
                    )),
            );
        fill_box()
            .absolute()
            .inset_0()
            .occlude()
            .when(self.shell.desktop.is_none(), |d| d.bg(rgba(0x12223e68)))
            .child(card)
    }
}
