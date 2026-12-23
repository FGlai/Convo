use super::*;
use gpui_kit::component::tooltip::Tooltip;

pub const INK: u32 = 0x18253c;
pub const MUTED: u32 = 0x68778f;
pub const QUIET: u32 = 0x8492a8;
pub const LINE: u32 = 0xe2e8f1;
pub const WHITE: u32 = 0xffffff;
pub const BLUE: u32 = 0x3864f6;
pub const BLUE_BG: u32 = 0xeef3ff;
pub const GREEN: u32 = 0x0d9875;
pub const RED: u32 = 0xdc4d62;
pub const AMBER: u32 = 0xc37b16;
pub const VIOLET: u32 = 0x8561ec;
pub const NIGHT: u32 = 0x121b2c;
pub const NIGHT_EDGE: u32 = 0x283449;
pub const CODE_MUTE: u32 = 0x99a9c1;
pub const FONT: &str = "Microsoft YaHei UI";
pub const LATIN: &str = "Segoe UI";
pub const MONO: &str = "Consolas";

pub fn row() -> Div {
    div().flex().flex_row().items_center()
}
pub fn column() -> Div {
    div().flex().flex_col().min_w_0()
}
pub fn fill_box() -> Div {
    div().flex().items_center().justify_center()
}
pub fn gap() -> Div {
    div().flex_1().min_w_0()
}
pub fn text(s: impl Into<SharedString>, size: f32, color: u32) -> Div {
    div()
        .text_size(px(size))
        .line_height(px((size * 1.52).round()))
        .text_color(rgb(color))
        .child(s.into())
}
pub fn strong(s: impl Into<SharedString>, size: f32, color: u32) -> Div {
    text(s, size, color).font_weight(FontWeight::SEMIBOLD)
}
pub fn icon(name: &str, side: f32, color: u32) -> Svg {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(px(side))
        .flex_shrink_0()
        .text_color(rgb(color))
}

pub fn logo() -> impl IntoElement {
    fill_box()
        .flex_shrink_0()
        .relative()
        .w(px(34.))
        .h(px(31.))
        .child(
            svg()
                .data(include_bytes!("../../assets/mark-main.svg"))
                .size(px(34.))
                .text_color(rgb(0x2697d7))
                .absolute()
                .inset_0(),
        )
        .child(
            svg()
                .data(include_bytes!("../../assets/mark-top.svg"))
                .size(px(34.))
                .text_color(rgb(0xa9d4ec))
                .absolute()
                .inset_0(),
        )
        .child(
            svg()
                .data(include_bytes!("../../assets/mark-bottom.svg"))
                .size(px(34.))
                .text_color(rgb(0x92cbe9))
                .absolute()
                .inset_0(),
        )
}
pub fn depth(level: usize) -> Vec<BoxShadow> {
    let (y, r, a) = match level {
        1 => (2., 5., 0x08),
        2 => (5., 14., 0x16),
        3 => (8., 24., 0x23),
        _ => (18., 54., 0x36),
    };
    vec![
        BoxShadow::new(px(0.), px(y), rgba(0x192e5500 | a).into()).blur_radius(px(r)),
        BoxShadow::new(px(0.), px(1.), rgba(0x192e5508).into()).blur_radius(px(3.)),
    ]
}
pub fn surface() -> Div {
    column()
        .bg(rgb(WHITE))
        .border_1()
        .border_color(rgb(LINE))
        .rounded(px(14.))
        .shadow(depth(1))
}
pub fn panel(id: impl Into<ElementId>) -> Stateful<Div> {
    surface()
        .id(id)
        .relative()
        .gap(px(13.))
        .p(px(18.))
        .hover(|s| s.shadow(depth(2)).border_color(rgb(0xcdd9f1)).top(px(-1.)))
}
pub fn tone(t: &str) -> (u32, u32) {
    match t {
        "success" | "up" => (GREEN, 0xe6f8f2),
        "danger" | "error" | "down" => (RED, 0xffeff1),
        "warn" | "warning" => (AMBER, 0xfff6e2),
        "default" => (MUTED, 0xf1f4f9),
        "purple" => (VIOLET, 0xf2efff),
        _ => (BLUE, BLUE_BG),
    }
}
pub fn pill(label: impl Into<SharedString>, foreground: u32, background: u32) -> Div {
    row()
        .justify_center()
        .rounded(px(6.))
        .px(px(8.))
        .h(px(23.))
        .bg(rgb(background))
        .child(strong(label, 11.5, foreground).whitespace_nowrap())
}
pub fn dot(color: u32) -> Div {
    div()
        .size(px(7.))
        .flex_shrink_0()
        .rounded_full()
        .bg(rgb(color))
}
pub fn rule() -> Div {
    div()
        .w(px(1.))
        .h(px(19.))
        .bg(rgb(LINE))
        .flex_shrink_0()
        .mx(px(5.))
}
pub fn hint(el: Stateful<Div>, tooltip: impl Into<SharedString>) -> Stateful<Div> {
    let value = tooltip.into();
    el.tooltip(move |win, cx| Tooltip::new(value.clone()).build(win, cx))
        .tooltip_show_delay(Duration::from_millis(280))
}
pub fn spin(side: f32, color: u32) -> impl IntoElement {
    icon("loader-circle", side, color).with_timed_transformation(TimedTransformation::rotation(
        Duration::from_millis(820),
        Transformation::default(),
    ))
}
#[derive(Clone, Copy)]
pub enum Button {
    Primary,
    Soft,
    Plain,
    Subtle,
    Dark,
    DarkOn,
    Warn,
}
pub fn button(id: impl Into<ElementId>, glyph: &str, label: &str, kind: Button) -> Stateful<Div> {
    let (fg, bg, border, hot) = match kind {
        Button::Primary => (WHITE, BLUE, BLUE, 0x234ee1),
        Button::Soft => (BLUE, BLUE_BG, BLUE_BG, 0xe0eaff),
        Button::Plain => (0x47566e, WHITE, LINE, 0xf3f6fc),
        Button::Subtle => (0x5b6981, WHITE, WHITE, 0xf0f3f9),
        Button::Dark => (0xc0cde0, NIGHT, NIGHT, NIGHT_EDGE),
        Button::DarkOn => (0xd9e8ff, 0x283950, 0x344560, 0x324665),
        Button::Warn => (RED, 0xffedf1, 0xffedf1, 0xffdfe6),
    };
    row()
        .id(id)
        .gap(px(7.))
        .justify_center()
        .h(px(34.))
        .flex_shrink_0()
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .rounded(px(8.))
        .text_color(rgb(fg))
        .border_1()
        .border_color(rgb(border))
        .bg(rgb(bg))
        .when(label.is_empty(), |d| d.w(px(34.)))
        .when(!label.is_empty(), |d| d.px(px(13.)).whitespace_nowrap())
        .hover(move |s| s.bg(rgb(hot)).border_color(rgb(hot)))
        .cursor_pointer()
        .when(!glyph.is_empty(), |d| d.child(icon(glyph, 16., fg)))
        .when(!label.is_empty(), |d| d.child(label.to_string()))
}
pub fn number(v: f64) -> String {
    format!("{v:.2}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}
