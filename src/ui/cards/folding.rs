//! Folding is presentation only. Never serialize summaries into the panel
//! tree or read free-form input values to construct a collapsed preview.
use super::*;
use convo::analysis::Records;
use convo::stream::Stream;

fn fact(n: &Node, stream: &Stream, records: &Records) -> Option<String> {
    let mut rendered;
    let n = if !n.text("sourceId").is_empty()
        || n.kind == Kind::Metric && n.props.contains_key("aggregate")
    {
        rendered = n.clone();
        if let Err(message) = records.populate(&mut rendered, &stream.forest, &stream.model) {
            return Some(message);
        }
        &rendered
    } else {
        n
    };
    match n.kind {
        Kind::List => {
            let items = n
                .bind()
                .and_then(|key| stream.model.get(&key).as_array())
                .map(Vec::as_slice)
                .unwrap_or_else(|| n.array("items"));
            let done = items.iter().filter(|item| item["done"] == true).count();
            Some(format!("已完成 {done} / {} 项", items.len()))
        }
        Kind::Progress => Some(format!(
            "{} {}%",
            n.text("label"),
            number(stream.model.progress(n))
        )),
        Kind::Metric => Some(format!("{} {}", n.label("value"), n.text("delta"))),
        Kind::Table => Some(format!("{} 行数据", n.array("rows").len())),
        Kind::Chart => Some(format!("{} 个数据点", n.array("data").len())),
        Kind::Field => Some("表单字段".into()),
        _ => None,
    }
}

fn summary(node: &Node, stream: &Stream, records: &Records) -> String {
    let children = stream.forest.children(&node.id);
    let child = |kind| {
        children
            .iter()
            .filter_map(|id| stream.forest.nodes.get(id))
            .find(|n| n.kind == kind)
    };
    let info = fact(node, stream, records)
        .or_else(|| {
            [Kind::List, Kind::Progress, Kind::Table, Kind::Chart]
                .into_iter()
                .find_map(|kind| child(kind).and_then(|n| fact(n, stream, records)))
        })
        .or_else(|| {
            ["subtitle", "tag", "hint"]
                .into_iter()
                .map(|key| node.text(key))
                .find(|s| !s.trim().is_empty())
                .map(str::to_owned)
        })
        .or_else(|| child(Kind::Text).map(|n| n.label("text")))
        .unwrap_or_else(|| {
            if !children.is_empty() {
                let mut labels = children
                    .iter()
                    .filter_map(|id| stream.forest.nodes.get(id))
                    .map(|n| {
                        if n.text("title").is_empty() {
                            n.text("label")
                        } else {
                            n.text("title")
                        }
                    })
                    .filter(|s| !s.trim().is_empty())
                    .take(3)
                    .collect::<Vec<_>>()
                    .join(" · ");
                if labels.is_empty() {
                    labels = format!("包含 {} 个组件", children.len());
                }
                labels
            } else {
                CATALOG
                    .iter()
                    .find(|entry| entry.kind == node.kind)
                    .map(|entry| entry.name.clone())
                    .unwrap_or_else(|| "卡片".to_owned())
            }
        });
    info.trim()
        .chars()
        .take(110)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

impl View {
    pub(in crate::ui) fn fold(&self, id: &str) -> Option<CardFold> {
        self.history.layout.folded.get(id).copied()
    }

    pub(super) fn card_summary(&self, id: &str) -> String {
        let stream = &self.engine.stream;
        stream
            .forest
            .nodes
            .get(id)
            .map(|n| summary(n, stream, &self.history.analysis))
            .unwrap_or_default()
    }

    pub(super) fn fold_button(&self, id: &str, cx: &Context<Self>) -> Stateful<Div> {
        let folded = self.fold(id).is_some();
        let (icon, hint) = if folded {
            ("chevron-down", "展开卡片")
        } else {
            ("chevron-up", "折叠为标题 · 更多方式在右侧菜单")
        };
        self.command(
            self.hint(
                button(
                    format!("fold-{id}"),
                    icon,
                    "",
                    if folded { Button::Soft } else { Button::Subtle },
                )
                .size(px(23.)),
                hint,
            ),
            Cmd::FoldCard(id.to_owned(), (!folded).then_some(CardFold::Title)),
            cx,
        )
    }

    pub(in crate::ui) fn folded_card(
        &self,
        id: &str,
        mode: CardFold,
        width: f32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let key = id.to_owned();
        let label = self.card_label(id);
        let compact = mode == CardFold::Title;
        let width = width.min(if compact { 294. } else { 392. });
        let title = column()
            .id(format!("open-folded-{id}"))
            .min_w_0()
            .flex_1()
            .h_full()
            .justify_center()
            .gap(px(1.))
            .cursor_pointer()
            .child(strong(label.clone(), 13., INK).truncate())
            .when(!compact, |d| {
                d.child(text(self.card_summary(id), 12., MUTED).truncate())
            });
        let folded = row()
            .relative()
            .flex_shrink_0()
            .w(px(width))
            .max_w_full()
            .h(px(if compact { 36. } else { 54. }))
            .pl(px(if width < 184. { 6. } else { 12. }))
            .pr(px(5.))
            .gap(px(4.))
            .rounded(px(11.))
            .border_1()
            .border_color(rgb(0xcdd9f1))
            .bg(rgb(WHITE))
            .children(self.shell.hit_area(11.))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |view, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    view.open_menu(Cmd::CardMenu(key.clone()), e.position);
                    cx.notify();
                }),
            )
            .child(self.command(
                self.hint(title, format!("展开 · {label}")),
                Cmd::FoldCard(id.into(), None),
                cx,
            ))
            .child(self.card_tools(id, cx));
        row()
            .w_full()
            .justify_center()
            .child(folded)
            .into_any_element()
    }

    pub(super) fn card_fold_options(&self, id: &str, items: &mut MenuItems) {
        let current = self.fold(id);
        for (mode, label, glyph) in [
            (Some(CardFold::Title), "折叠为标题", "chevron-up"),
            (Some(CardFold::Summary), "折叠为摘要", "panel-top"),
            (None, "展开卡片", "chevron-down"),
        ] {
            items.push((
                label.into(),
                glyph.into(),
                Cmd::FoldCard(id.into(), mode),
                mode == current,
            ));
        }
    }

    pub(in crate::ui) fn fold_menu(&self, items: &mut MenuItems) {
        for (mode, label, glyph) in [
            (Some(CardFold::Title), "全部折叠为标题", "fold-vertical"),
            (Some(CardFold::Summary), "全部折叠为摘要", "panel-top"),
            (None, "展开全部卡片", "unfold-vertical"),
        ] {
            items.push((label.into(), glyph.into(), Cmd::FoldCards(mode), false));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Records, Stream, summary};
    use serde_json::json;

    #[test]
    fn summary_reads_checklist_counts_without_disclosing_drafts() {
        let snapshot = r#"{"id":"c","type":"card","props":{"title":"任务","subtitle":"说明"}}
{"id":"l","type":"list","parentId":"c","props":{"bind":"/items","items":[{"text":"A","done":false}]}}
{"id":"i","type":"field","parentId":"c","props":{"bind":"/draft","label":"备注"}}"#;
        let mut stream = Stream::from_snapshot(snapshot, Default::default()).unwrap();
        let before = stream.forest.snapshot();
        stream.model.set("/draft", json!("private"));
        assert_eq!(
            summary(&stream.forest.nodes["c"], &stream, &Records::default()),
            "已完成 0 / 1 项"
        );
        stream.model.set(
            "/items",
            json!([{"done":true,"text":"sensitive"},{"done":false}]),
        );
        assert_eq!(
            summary(&stream.forest.nodes["c"], &stream, &Records::default()),
            "已完成 1 / 2 项"
        );
        assert_eq!(
            summary(&stream.forest.nodes["i"], &stream, &Records::default()),
            "表单字段"
        );
        assert_eq!(stream.forest.snapshot(), before);
    }

    #[test]
    fn a_summary_is_one_bounded_line() {
        let raw = json!({"id":"c","type":"card","props":{"title":"标题","subtitle":"一\n二\t".repeat(50)}}).to_string();
        let stream = Stream::from_snapshot(&raw, Default::default()).unwrap();
        let text = summary(&stream.forest.nodes["c"], &stream, &Records::default());
        assert_eq!(text.chars().count(), 110);
        assert!(!text.chars().any(char::is_control));
    }

    #[test]
    fn linked_summaries_read_the_same_projection_as_the_open_card() {
        let snapshot = r#"{"id":"t","type":"table","props":{"columns":["x","y"],"rows":[["A",14],["B",26]]}}
{"id":"m","type":"metric","props":{"label":"均值","aggregate":"average","sourceId":"t","column":"y"}}
{"id":"c","type":"chart","props":{"sourceId":"t","x":"x","y":"y"}}"#;
        let stream = Stream::from_snapshot(snapshot, Default::default()).unwrap();
        let records = Records::default();
        assert_eq!(summary(&stream.forest.nodes["m"], &stream, &records), "20");
        assert_eq!(
            summary(&stream.forest.nodes["c"], &stream, &records),
            "2 个数据点"
        );
        assert!(stream.forest.nodes["m"].text("value").is_empty());
    }
}
