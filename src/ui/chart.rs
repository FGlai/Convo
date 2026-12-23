use super::*;

fn x_fraction(i: usize, count: usize, bars: bool) -> f32 {
    if bars || count == 1 {
        (i as f32 + 0.5) / count as f32
    } else {
        i as f32 / (count - 1) as f32
    }
}

fn points(
    bounds: Bounds<Pixels>,
    data: &[f32],
    lo: f32,
    hi: f32,
    bars: bool,
) -> Vec<Point<Pixels>> {
    data.iter()
        .enumerate()
        .map(|(i, v)| {
            point(
                bounds.left() + bounds.size.width * x_fraction(i, data.len(), bars),
                bounds.bottom() - bounds.size.height * ((v - lo) / (hi - lo).max(f32::EPSILON)),
            )
        })
        .collect()
}

fn bars(
    win: &mut Window,
    b: Bounds<Pixels>,
    points: &[Point<Pixels>],
    zero: Pixels,
    selected: Option<usize>,
    offset: f32,
    color: u32,
) {
    let step = b.size.width / points.len() as f32;
    let width = (step * if offset == 0. { 0.6 } else { 0.32 }).min(px(48.));
    for (i, p) in points.iter().enumerate() {
        let y = p.y.min(zero);
        let height = (p.y.max(zero) - y).max(px(1.));
        let bounds = Bounds::new(point(p.x + width * (offset - 0.5), y), size(width, height));
        let shade = if selected == Some(i) && color == BLUE {
            0x2048cc
        } else {
            color
        };
        win.paint_quad(fill(bounds, rgb(shade)));
    }
}

fn curve(path: &mut PathBuilder, points: &[Point<Pixels>]) {
    let Some(first) = points.first() else { return };
    path.move_to(*first);
    for p in points.windows(2) {
        let gap = (p[1].x - p[0].x) * 0.40;
        // Both controls remain inside the interval's bounding box: no visual
        // overshoot, even for a series with alternating large and small values.
        path.cubic_bezier_to(
            p[1],
            point(p[0].x + gap, p[0].y),
            point(p[1].x - gap, p[1].y),
        );
    }
}

fn line(win: &mut Window, points: &[Point<Pixels>], color: u32, weight: f32) {
    if points.len() < 2 {
        return;
    }
    let mut builder = PathBuilder::stroke(px(weight));
    curve(&mut builder, points);
    if let Ok(path) = builder.build() {
        win.paint_path(path, rgb(color));
    }
}

fn area(win: &mut Window, b: Bounds<Pixels>, points: &[Point<Pixels>], color: u32) {
    if points.len() < 2 {
        return;
    }
    let mut builder = PathBuilder::fill();
    curve(&mut builder, points);
    builder.line_to(point(b.right(), b.bottom()));
    builder.line_to(point(b.left(), b.bottom()));
    builder.close();
    if let Ok(path) = builder.build() {
        win.paint_path(
            path,
            linear_gradient(
                180.,
                linear_color_stop(rgba(color << 8 | 0x32), 0.),
                linear_color_stop(rgba(color << 8 | 0x01), 1.),
            ),
        );
    }
}

fn circle(win: &mut Window, p: Point<Pixels>, r: f32, color: u32) {
    win.paint_quad(quad(
        Bounds::new(
            point(p.x - px(r), p.y - px(r)),
            size(px(2. * r), px(2. * r)),
        ),
        px(r),
        rgb(color),
        px(0.),
        rgb(color),
        BorderStyle::default(),
    ));
}

fn scale(values: impl Iterator<Item = f32>) -> (f32, f32, usize) {
    let mut lo = 0.0f32;
    let mut hi = 0.0f32;
    for v in values {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    if hi - lo < 0.0001 {
        return (0., 1., 4);
    }
    let raw = (hi - lo) / 4.;
    let ten = 10f32.powf(raw.log10().floor());
    let step = [1., 2., 2.5, 5., 10.]
        .into_iter()
        .find(|n| *n * ten >= raw)
        .unwrap_or(10.)
        * ten;
    let min = (lo / step).floor() * step;
    let max = (hi / step).ceil() * step;
    (
        min,
        max,
        ((max - min) / step).round().clamp(1., 6.) as usize,
    )
}

impl View {
    pub(super) fn metric(&self, n: &Node, width: f32, cx: &Context<Self>) -> AnyElement {
        let compact = width < 191.;
        let values: Vec<_> = n
            .array("spark")
            .iter()
            .filter_map(|v| v.as_f64().map(|x| x as f32))
            .collect();
        let tone_name = n.text("tone");
        let color = match tone_name {
            "info" => VIOLET,
            "warn" => 0xe6a32a,
            "down" => 0xf06f86,
            _ => BLUE,
        };
        let (fg, bg) = tone(if n.text("delta").starts_with('+') {
            "up"
        } else {
            tone_name
        });
        let mut sub = row().gap(px(6.)).h(px(26.));
        if !n.text("delta").is_empty() {
            sub = sub.child(
                row()
                    .h(px(22.))
                    .px(px(6.))
                    .gap(px(3.))
                    .rounded(px(5.))
                    .bg(rgb(bg))
                    .child(icon(
                        if tone_name == "down" {
                            "trending-down"
                        } else {
                            "trending-up"
                        },
                        13.,
                        fg,
                    ))
                    .child(strong(n.label("delta"), 12., fg).font_family(LATIN)),
            );
            if width > 233.
                && (n.text("delta").starts_with(['+', '-']) || !n.text("hint").is_empty())
            {
                sub = sub.child(text(
                    if n.text("hint").is_empty() {
                        "环比".into()
                    } else {
                        n.label("hint")
                    },
                    11.5,
                    QUIET,
                ));
            }
        }
        if !compact && values.len() > 1 {
            sub = sub.child(gap()).child(
                canvas(
                    |_, _, _| (),
                    move |b, _, win, _| {
                        let min = values.iter().copied().fold(f32::INFINITY, f32::min);
                        let max = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                        let pts = points(b, &values, min - 1., max + 1., false);
                        area(win, b, &pts, color);
                        line(win, &pts, color, 1.8);
                    },
                )
                .w(px((width * 0.32).min(95.)))
                .h(px(27.)),
            );
        }
        let tools = !self.floating(&n.id);
        let inline = width >= 312.;
        if tools && inline {
            sub = sub.child(gap()).child(self.card_tools(&n.id, cx));
        }
        panel(format!("metric-{}", n.id))
            .gap(px(3.))
            .p(px(if compact { 10. } else { 15. }))
            .px(px(if compact { 11. } else { 18. }))
            .when(tools && !inline, |d| d.pb(px(4.)))
            .child(text(n.label("label"), 12.5, MUTED).truncate())
            .child(
                strong(
                    n.label("value"),
                    if width < 151. {
                        17.
                    } else if compact {
                        20.
                    } else {
                        25.
                    },
                    INK,
                )
                .font_family(LATIN)
                .font_weight(FontWeight::BOLD)
                .truncate(),
            )
            .child(sub)
            .when(tools && !inline, |d| {
                d.child(row().justify_end().child(self.card_tools(&n.id, cx)))
            })
            .into_any_element()
    }

    pub(super) fn chart(&self, n: &Node, width: f32, cx: &Context<Self>) -> AnyElement {
        let samples = n.array("data");
        let values: Vec<_> = samples
            .iter()
            .filter_map(|p| p["value"].as_f64().map(|v| v as f32))
            .collect();
        let prev: Vec<_> = samples
            .iter()
            .filter_map(|p| p["previous"].as_f64().map(|v| v as f32))
            .collect();
        let compare = values.len() == prev.len();
        let count = values.len();
        if count == 0 {
            return div().into_any_element();
        }
        let bar = n.text("chartStyle") == "bar";
        let (lo, hi, steps) = scale(
            values
                .iter()
                .chain(prev.iter().filter(|_| compare))
                .copied(),
        );
        let height = if width < 520. { 119. } else { 149. };
        let index = self
            .selected_mark
            .as_ref()
            .filter(|(id, i)| id == &n.id && *i < count)
            .map(|pair| pair.1);
        let unit = n.text("unit");
        let mut header = row()
            .h(px(19.))
            .gap(px(7.))
            .when(!unit.is_empty(), |d| {
                d.child(text(format!("单位 · {unit}"), 12., QUIET))
            })
            .child(gap())
            .child(dot(BLUE))
            .child(text(
                if n.text("legend").is_empty() {
                    "本期".to_owned()
                } else {
                    n.label("legend")
                },
                12.,
                MUTED,
            ));
        if compare {
            header = header
                .child(div().w(px(9.)))
                .child(dot(0x9fb3d7))
                .child(text(
                    if n.text("compare").is_empty() {
                        "同期".to_owned()
                    } else {
                        n.label("compare")
                    },
                    12.,
                    MUTED,
                ));
        }
        let mut axis = column().w(px(40.)).h(px(height)).relative().flex_shrink_0();
        for i in 0..=steps {
            let r = i as f32 / steps as f32;
            let tick = number((hi - (hi - lo) * r) as f64);
            axis = axis.child(
                text(tick, 11.5, QUIET)
                    .font_family(LATIN)
                    .absolute()
                    .top(px(r * height - 9.))
                    .left(px(1.))
                    .max_w(px(38.))
                    .truncate(),
            );
        }
        let plot = canvas(
            |_, _, _| (),
            move |b, _, win, _| {
                for i in 0..=steps {
                    let y = b.top() + b.size.height * (i as f32 / steps as f32);
                    win.paint_quad(fill(
                        Bounds::new(point(b.left(), y), size(b.size.width, px(1.))),
                        rgb(0xeaf0f7),
                    ));
                }
                let pts = points(b, &values, lo, hi, bar);
                if bar {
                    let zero = b.bottom() - b.size.height * (-lo / (hi - lo));
                    win.paint_quad(fill(
                        Bounds::new(point(b.left(), zero), size(b.size.width, px(1.))),
                        rgb(0xc0cde0),
                    ));
                    if compare {
                        let reference = points(b, &prev, lo, hi, true);
                        bars(win, b, &reference, zero, index, 0.55, 0xadc0df);
                    }
                    bars(
                        win,
                        b,
                        &pts,
                        zero,
                        index,
                        if compare { -0.55 } else { 0. },
                        BLUE,
                    );
                    return;
                }
                area(win, b, &pts, BLUE);
                if compare {
                    let ref_pts = points(b, &prev, lo, hi, false);
                    line(win, &ref_pts, 0xadc0df, 1.9);
                    if count == 1 {
                        circle(win, ref_pts[0], 4., 0xadc0df);
                    }
                }
                if let Some(i) = index {
                    win.paint_quad(fill(
                        Bounds::new(point(pts[i].x, b.top()), size(px(1.), b.size.height)),
                        rgb(0xb9caf9),
                    ));
                }
                line(win, &pts, BLUE, 2.7);
                for (i, &p) in pts.iter().enumerate() {
                    if Some(i) == index {
                        circle(win, p, 7., 0xcad8ff);
                    }
                    if count <= 20 || Some(i) == index {
                        circle(win, p, 4., BLUE);
                        circle(win, p, 2., WHITE);
                    }
                }
            },
        )
        .size_full();
        let id = n.id.clone();
        let mut surface = div()
            .id(format!("plot-{}", n.id))
            .flex_1()
            .h(px(height))
            .relative()
            .child(plot)
            .on_hover(cx.listener(move |view, on: &bool, _, cx| {
                if !*on && view.selected_mark.as_ref().is_some_and(|m| m.0 == id) {
                    view.selected_mark = None;
                    cx.notify();
                }
            }));
        let max_label = samples
            .iter()
            .filter_map(|s| s["label"].as_str())
            .map(|s| {
                s.chars()
                    .take(24)
                    .map(|c| if c.is_ascii() { 7. } else { 12. })
                    .sum::<f32>()
            })
            .fold(0., f32::max);
        let tick_width = (max_label + 6.)
            .clamp(52., 126.)
            .min((width * 0.42).max(38.));
        let label_count =
            (((width - 60.) / (tick_width + 12.)).floor().max(2.) as usize).min(count);
        let mut labels = (0..label_count)
            .map(|i| {
                let intervals = (label_count - 1).max(1);
                (i * (count - 1) + intervals / 2) / intervals
            })
            .peekable();
        let centered = bar || count == 1;
        let radius = 0.5 / if centered { count } else { count - 1 } as f32;
        for (i, s) in samples.iter().enumerate() {
            let f = x_fraction(i, count, bar);
            let id = n.id.clone();
            let left = (f - radius).max(0.);
            let right = (f + radius).min(1.);
            let mut target = div()
                .id(format!("hit-{}-{i}", id))
                .absolute()
                .h_full()
                .top_0()
                .left(relative(left))
                .w(relative(right - left))
                .cursor_pointer()
                .on_hover(cx.listener(move |view, on: &bool, _, cx| {
                    if *on {
                        view.selected_mark = Some((id.clone(), i));
                        cx.notify();
                    }
                }));
            let label = s["label"].as_str().unwrap_or_default().to_string();
            if labels.peek() == Some(&i) {
                labels.next();
                let offset = if centered {
                    -tick_width / 2.
                } else if i == 0 {
                    -26.
                } else if i == count - 1 {
                    19. - tick_width
                } else {
                    -tick_width / 2.
                };
                target = target.child(
                    text(
                        label.clone(),
                        11.5,
                        if Some(i) == index { BLUE } else { MUTED },
                    )
                    .absolute()
                    .top(px(height + 8.))
                    .left(relative((f - left) / (right - left)))
                    .ml(px(offset))
                    .w(px(tick_width))
                    .text_center()
                    .truncate(),
                );
            }
            surface = surface.child(target);
            if Some(i) == index {
                let value = number(s["value"].as_f64().unwrap_or_default());
                let description = if compare {
                    format!(
                        "{value} / {} {unit}",
                        number(s["previous"].as_f64().unwrap_or_default())
                    )
                } else {
                    format!("{value} {unit}")
                };
                surface = surface.child(
                    row()
                        .absolute()
                        .left(relative(f))
                        .ml(px(if f > 0.55 { -183. } else { 8. }))
                        .max_w(px(180.))
                        .top(px(5.))
                        .h(px(30.))
                        .px(px(11.))
                        .rounded(px(7.))
                        .shadow(depth(2))
                        .bg(rgba(0x1e304ded))
                        .child(text(label, 11., 0xb7cff9).truncate())
                        .gap(px(7.))
                        .child(
                            strong(description, 12., WHITE)
                                .whitespace_nowrap()
                                .flex_shrink_0(),
                        ),
                );
            }
        }
        column()
            .gap(px(16.))
            .child(header)
            .child(row().pr(px(19.)).pb(px(24.)).child(axis).child(surface))
            .into_any_element()
    }
}
