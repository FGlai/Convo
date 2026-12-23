use convo::{
    catalog::{CATALOG, SCENES},
    protocol::{Kind, Model, Node, path},
    runtime::{Engine, Owner, Speed, State},
    stream::{MAX_LINE, MAX_NODES, Origin, Stream},
};
use serde_json::{Value, json};
use std::time::Duration;
fn scene(id: &str) -> Engine {
    Engine::demo(
        SCENES.iter().position(|s| s.id == id).unwrap(),
        Speed::Instant,
    )
}
fn done(e: &mut Engine) {
    e.advance(Duration::from_secs(20));
    assert!(!e.can_stop());
}
fn line(id: &str, parent: Option<&str>, kind: &str, props: Value) -> String {
    format!(
        "{}\n",
        json!({"id":id,"parentId":parent,"type":kind,"props":props})
    )
}
fn label(id: &str, text: &str) -> String {
    line(id, None, "text", json!({"text":text}))
}
fn append(s: &mut Stream, data: &str) {
    s.append(data, Origin::Agent)
}

#[test]
fn snapshots_keep_moved_siblings_and_drafts_but_do_not_resume_actions() {
    let mut e = scene("subscribe");
    e.stream.model.set("/email", json!("local@example.org"));
    e.stream.model.set("/renew", json!(false));
    e.action("submit").unwrap();
    assert!(e.confirmation.is_some());
    let snapshot =
        Stream::from_snapshot(&e.stream.forest.snapshot(), e.stream.model.clone()).unwrap();
    let previous = e.revision;
    e.restore_snapshot("恢复".into(), snapshot, Owner::Demo, Some("subscribe"));
    assert_eq!(e.revision, previous + 1);
    assert_eq!(e.stream.model.get("/email"), "local@example.org");
    assert_eq!(e.stream.model.get("/renew"), false);
    assert!(e.confirmation.is_none() && e.busy.is_none() && e.last_request.is_none());
    assert_eq!(e.state, State::Done);
    assert!(!e.can_stop());
    e.action("submit").unwrap();
    assert_eq!(
        e.confirmation.unwrap().payload["email"],
        "local@example.org"
    );

    let mut stream = Stream::default();
    append(&mut stream, &label("first", "一"));
    append(
        &mut stream,
        &line("box", None, "card", json!({"title":"列表"})),
    );
    append(
        &mut stream,
        &line("second", Some("box"), "text", json!({"text":"二"})),
    );
    append(
        &mut stream,
        &line("first", Some("box"), "text", json!({"text":"改"})),
    );
    append(&mut stream, "bad node\n");
    let restored = Stream::from_snapshot(&stream.forest.snapshot(), Model::default()).unwrap();
    assert_eq!(restored.forest.children("box"), ["second", "first"]);
    assert_eq!(restored.trace.errors, 0);
    assert!(Stream::from_snapshot("invalid", Model::default()).is_err());
}

#[test]
fn restored_monitor_revokes_old_stream_and_forgets_transient_errors() {
    let mut e = scene("monitor");
    let saved = Stream::from_snapshot(&e.stream.forest.snapshot(), e.stream.model.clone()).unwrap();
    let id = e.start_monitor().unwrap();
    e.advance(Duration::from_secs(1));
    e.response_error = Some("old".into());
    e.restore_snapshot("监控".into(), saved, Owner::Demo, Some("monitor"));
    assert!(e.epoch > id && e.elapsed.is_zero() && e.first_node.is_none());
    assert!(e.response_error.is_none() && e.notice.is_none());
    assert!(e.external_chunk(id, b"stale").is_err());
    assert!(e.can_monitor());
    let new_id = e.start_monitor().unwrap();
    assert!(e.next_sample(new_id).is_ok());
}

#[test]
fn a_valid_full_length_wire_line_is_still_restorable_after_normalization() {
    let mut line = r#"{"id":"full","type":"text","props":{"text":"x"}}"#.to_owned();
    line = line.replace(
        "\"x\"",
        &format!("\"{}\"", "x".repeat(MAX_LINE - line.len() + 1)),
    );
    assert_eq!(line.len(), MAX_LINE);
    let mut stream = Stream::default();
    append(&mut stream, &line);
    assert_eq!(stream.trace.errors, 0);
    let saved = stream.forest.snapshot();
    assert!(saved.len() > MAX_LINE + 1);
    let restored = Stream::from_snapshot(&saved, Model::default()).unwrap();
    assert_eq!(restored.forest.export(), stream.forest.export());
}

#[test]
fn built_in_forms_have_independent_fields_and_complete_local_save_actions() {
    for form in convo::templates::Registry::default().all() {
        let mut engine = scene("blank");
        engine.insert_template(form).unwrap();
        assert_eq!(engine.stream.trace.errors, 0, "{}", form.name);
        assert_eq!(engine.stream.forest.visible_count(), form.nodes().len());
        assert_eq!(engine.stream.forest.roots().len(), 1);
        let first = engine.stream.model.clone();
        assert!(!first.0.is_empty());
        let button = engine
            .stream
            .forest
            .iter()
            .find(|node| node.kind == Kind::Button)
            .unwrap();
        let save = button.id.clone();
        assert_eq!(button.text("actionId"), convo::actions::SAVE_LOCAL_FORM);
        assert!(engine.action(&save).unwrap_err().contains("请填写"));
        assert!(engine.confirmation.is_none());
        assert!(!engine.can_stop());
        for field in engine
            .stream
            .forest
            .iter()
            .filter(|n| n.kind == Kind::Field)
        {
            let path = field.bind().unwrap();
            if first.get(&path) == "" {
                let value = match field.text("inputType") {
                    "number" => json!(12),
                    "date" => json!("2026-12-22"),
                    "datetime" => json!("2026-12-22 17:10"),
                    _ => json!("已填写"),
                };
                engine.stream.model.set(&path, value);
            }
        }
        engine.insert_template(form).unwrap();
        assert_eq!(engine.stream.forest.roots().len(), 2);
        assert_eq!(engine.stream.model.0.len(), first.0.len() * 2);
        assert_eq!(engine.stream.trace.errors, 0);
        engine.action(&save).unwrap();
        let request = engine.confirmation.as_ref().unwrap();
        assert_eq!(request.payload.len(), first.0.len());
        assert!(
            request
                .payload
                .values()
                .all(|value| !value.is_null() && value != "")
        );
        let id = request.request_id;
        engine.confirm();
        assert!(!engine.finish_local_form(id + 1, true));
        assert!(engine.finish_local_form(id, true));
        assert_eq!(engine.state, State::Done);
        let restored = Stream::from_snapshot(
            &engine.stream.forest.snapshot(),
            engine.stream.model.clone(),
        )
        .unwrap();
        assert_eq!(restored.model, engine.stream.model);
    }
}

#[test]
fn homework_completion_and_local_records_follow_only_the_selected_children() {
    let registry = convo::templates::Registry::default();
    let template = registry.by_name("作业登记").unwrap();
    let mut engine = Engine::default();
    engine.clear_for_model("teacher");
    for _ in 0..2 {
        engine.insert_template(template).unwrap();
    }
    let toggles: Vec<_> = engine
        .stream
        .forest
        .iter()
        .filter(|node| node.kind == Kind::Toggle)
        .map(|node| node.bind().unwrap().into_owned())
        .collect();
    let bars: Vec<_> = engine
        .stream
        .forest
        .iter()
        .filter(|node| node.kind == Kind::Progress)
        .collect();
    let model = &mut engine.stream.model;
    assert_eq!(model.progress(bars[0]), 0.);
    model.set(&toggles[0], json!(true));
    assert_eq!(model.progress(bars[0]), 50.);
    model.set(&toggles[1], json!(true));
    assert_eq!(model.progress(bars[0]), 100.);
    assert_eq!(model.progress(bars[1]), 0.);
    let button = engine
        .stream
        .forest
        .iter()
        .find(|node| node.kind == Kind::Button)
        .unwrap();
    let request = convo::actions::Request::resolve(1, button, model).unwrap();
    model.set(&toggles[0], json!(false));
    let record = request.local_form_fields(button);
    assert_eq!(record.get(&toggles[0]), true);
    assert_eq!(record.get(&toggles[1]), true);
    assert!(record.get(&toggles[2]).is_null());
}

#[test]
fn model_follow_up_keeps_the_same_canvas_and_updates_only_named_nodes() {
    let mut engine = Engine::default();
    engine.clear_for_model("model");
    let revision = engine.revision;
    let initial = engine
        .begin_external(Owner::Model, "", false, None)
        .unwrap();
    let field = line(
        "child",
        None,
        "field",
        json!({"label":"姓名","bind":"/name"}),
    );
    engine.external_chunk(initial, field.as_bytes()).unwrap();
    engine.end_external(initial, true, "").unwrap();
    engine.stream.model.set("/name", json!("保留的草稿"));
    let next = engine
        .begin_external(Owner::Model, "", false, None)
        .unwrap();
    let patch = line(
        "child",
        None,
        "field",
        json!({"label":"学生姓名","bind":"/name","value":"默认姓名"}),
    ) + &line(
        "work",
        None,
        "field",
        json!({"label":"作业","bind":"/work"}),
    );
    engine.external_chunk(next, patch.as_bytes()).unwrap();
    engine.end_external(next, true, "").unwrap();
    assert_eq!(engine.revision, revision);
    assert_eq!(engine.stream.forest.visible_count(), 2);
    assert_eq!(
        engine.stream.forest.nodes["child"].text("label"),
        "学生姓名"
    );
    assert_eq!(engine.stream.model.get("/name"), "保留的草稿");
    engine.clear_for_model("model");
    assert_ne!(engine.revision, revision);
    assert!(engine.stream.forest.nodes.is_empty());
    assert!(engine.stream.model.0.is_empty());
}

#[test]
fn every_template_is_insertable_and_roundtrips() {
    let mut e = scene("blank");
    assert!(CATALOG.len() >= 20);
    for (i, t) in CATALOG.iter().enumerate() {
        let n = Node {
            id: String::new(),
            parent_id: None,
            kind: t.kind,
            props: t.props.clone(),
        };
        let id = e
            .add_node(n)
            .unwrap_or_else(|m| panic!("{}: {}", t.name, m));
        assert_eq!(e.stream.forest.roots()[i], id);
    }
    let export = e.stream.forest.export();
    let mut stream = Stream::default();
    append(&mut stream, &export);
    assert_eq!(stream.forest.export(), export);
    assert_eq!(stream.trace.errors, 0);
}

#[test]
fn each_scene_renders_across_all_common_chunk_sizes() {
    for scene in SCENES.iter() {
        let src = scene.ndjson();
        for width in [1, 2, 7, 32, 127, 4096] {
            let mut s = Stream::default();
            for chunk in src.as_bytes().chunks(width) {
                s.push(chunk, Origin::Scene)
            }
            s.finish(Origin::Scene);
            assert_eq!(s.trace.chars, src.chars().count() as u64);
            assert_eq!(
                s.forest.visible_count(),
                src.lines().count(),
                "{} {:?}",
                scene.id,
                s.trace.lines
            );
            assert_eq!(s.trace.errors, 0);
            assert!(s.partial().is_empty());
        }
    }
}

#[test]
fn utf8_crlf_bom_unterminated_and_empty_lines() {
    let text = format!(
        "\u{feff}{}\r\n\r\n  \n{}",
        label("一", "中🙂文").trim_end(),
        label("二", "👩‍💻").trim_end()
    );
    for cut in 0..=text.len() {
        let mut s = Stream::default();
        s.push(&text.as_bytes()[..cut], Origin::Agent);
        assert!(!s.partial().contains('�'));
        s.push(&text.as_bytes()[cut..], Origin::Agent);
        assert_eq!(s.trace.received, 1);
        s.finish(Origin::Agent);
        assert_eq!(s.forest.nodes["一"].text("text"), "中🙂文");
        assert_eq!(s.forest.nodes["二"].text("text"), "👩‍💻");
        assert_eq!(s.trace.chars, text.chars().count() as u64);
    }
}
#[test]
fn malformed_schema_and_unknown_nodes_are_isolated() {
    let mut e = scene("blank");
    e.inject_faults();
    assert_eq!(e.stream.trace.errors, 3);
    assert_eq!(e.stream.forest.roots().len(), 4);
    assert_eq!(e.stream.forest.nodes["recovered"].kind, Kind::Alert);
    assert!(
        e.stream
            .trace
            .lines
            .iter()
            .take(3)
            .all(|l| l.error.is_some())
    );
    assert_eq!(
        e.stream
            .forest
            .iter()
            .filter(|n| n.kind == Kind::Error)
            .count(),
        3
    );
}
#[test]
fn invalid_utf8_and_huge_records_recover() {
    let mut s = Stream::default();
    s.push(b"\xff\xab\n", Origin::Agent);
    for _ in 0..3 {
        s.push(&vec![b'x'; MAX_LINE], Origin::Agent)
    }
    assert!(s.partial().len() <= MAX_LINE);
    append(&mut s, &format!("\n{}", label("safe", "ok")));
    assert_eq!(s.trace.errors, 2);
    assert_eq!(s.forest.nodes["safe"].text("text"), "ok");
}
#[test]
fn incomplete_record_never_becomes_a_node_until_delimited() {
    let mut s = Stream::default();
    let text = label("a", "双引号 \"、反斜线 \\、换行\n安全");
    s.push(text.trim_end().as_bytes(), Origin::Agent);
    assert!(s.forest.nodes.is_empty());
    assert_eq!(s.partial(), text.trim_end());
    s.push(b"\n", Origin::Agent);
    assert_eq!(s.trace.received, 1);
}
#[test]
fn replacing_a_parent_preserves_children_and_order() {
    let mut s = Stream::default();
    append(
        &mut s,
        &[
            line("child", Some("parent"), "text", json!({"text":"a"})),
            line("parent", None, "card", json!({"title":"first"})),
            label("b", "two"),
            line("parent", None, "row", json!({"cols":2})),
        ]
        .concat(),
    );
    assert_eq!(s.forest.visible_count(), 3);
    assert_eq!(s.forest.children("parent"), ["child"]);
    assert_eq!(s.forest.roots(), ["parent", "b"]);
    append(&mut s, &label("child", "moved"));
    assert!(s.forest.children("parent").is_empty());
    assert_eq!(s.forest.roots(), ["parent", "b", "child"]);
}
#[test]
fn missing_parent_visible_after_flush() {
    let mut s = Stream::default();
    let row = line("a", Some("missing"), "row", json!({}));
    s.push(row.as_bytes(), Origin::Agent);
    assert_eq!(s.forest.visible_count(), 0);
    s.finish(Origin::Agent);
    assert_eq!(s.forest.visible_count(), 2);
    assert_eq!(s.trace.errors, 1);
    assert!(s.forest.nodes["a"].parent_id.is_none());
}
#[test]
fn cycles_and_incompatible_reparenting_do_not_damage_old_tree() {
    let mut s = Stream::default();
    let row = |id, p| line(id, p, "row", json!({}));
    append(
        &mut s,
        &[
            row("a", None),
            row("b", Some("a")),
            row("c", Some("b")),
            row("a", Some("c")),
            row("self", Some("self")),
            label("b", "can't replace container"),
        ]
        .concat(),
    );
    assert_eq!(s.trace.errors, 3);
    assert_eq!(s.forest.nodes["b"].kind, Kind::Row);
    assert_eq!(s.forest.visible_count(), 6);
}
#[test]
fn depth_and_retained_history_are_bounded() {
    let mut s = Stream::default();
    for i in 0..17 {
        let p = (i > 0).then(|| format!("p{}", i - 1));
        append(
            &mut s,
            &line(&format!("p{i}"), p.as_deref(), "row", json!({})),
        );
    }
    assert_eq!(s.trace.errors, 1);
    for i in 0..MAX_NODES + 100 {
        append(&mut s, &label(&i.to_string(), "ok"));
    }
    assert!(s.forest.nodes.len() <= MAX_NODES + 1);
    assert_eq!(s.trace.lines.len(), 600);
    assert!(s.trace.received > 1000);
    append(&mut s, &label("2", "still updates"));
    assert_eq!(s.forest.nodes["2"].text("text"), "still updates");
}
#[test]
fn invalid_values_fail_validation_without_panics() {
    for (k, p) in [
        ("row", json!({"cols":0})),
        (
            "field",
            json!({"label":"x","bind":"/x","inputType":"select"}),
        ),
        ("metric", json!({"label":"ok","value":null})),
        ("table", json!({"columns":["x"],"rows":[["a","b"]]})),
        ("button", json!({"label":"No action"})),
        ("chart", json!({"data":[{"label":"a","value":"no"}]})),
        (
            "button",
            json!({"label":"example","actionId":"echo","context":{"x":"@path:__proto__"}}),
        ),
        ("list", json!({"items":[null]})),
        ("tooltip", json!({"text":{}})),
        ("timeline", json!({})),
    ] {
        assert!(Node::parse(&line("x", None, k, p)).is_err(), "{k}");
    }
}
#[test]
fn bindings_are_flat_scoped_and_support_legacy_command() {
    let mut m = Model::default();
    m.set("/a", json!("base"));
    m.set(" @command:/a/b", json!(42));
    assert_eq!(m.get("@path:/a/b"), 42);
    assert_eq!(m.get("/a"), "base");
    for k in [
        "",
        "/",
        "/x//y",
        "/__proto__/x",
        "/constructor",
        "/a/..",
        "bad",
    ] {
        assert_eq!(path(k), None)
    }
    let node=Node::parse(&line("b",None,"button",json!({"actionId":"echo","label":"Submit","context":{"x":"@path:/a/b","v":"lit","u":"@path:/missing"}}))).unwrap();
    assert_eq!(
        Value::Object(m.resolve(&node)),
        json!({"x":42,"v":"lit","u":null})
    );
}
#[test]
fn interruption_revokes_raw_tail_and_preserves_inputs() {
    let mut e = Engine::demo(0, Speed::Slow);
    assert!(e.stream.forest.visible_count() > 0);
    assert!(e.stream.in_line());
    e.advance(Duration::from_millis(45));
    e.pause_or_resume();
    let count = e.stream.trace.chars;
    e.advance(Duration::from_secs(40));
    assert_eq!(count, e.stream.trace.chars);
    e.pause_or_resume();
    e.interrupt();
    assert!(!e.stream.in_line());
    assert_eq!(e.state, State::Stopped);
    e.add_node(Node::parse(&label("test", "ok")).unwrap())
        .unwrap();
    assert_eq!(e.stream.trace.errors, 0);
    e.play_scene(2);
    done(&mut e);
    assert!(!e.stream.forest.nodes.contains_key("test"));
}
#[test]
fn inserting_while_streaming_preserves_partial_record() {
    let mut e = Engine::demo(0, Speed::Normal);
    let before = e.stream.partial().to_owned();
    e.inject_faults();
    assert_eq!(before, e.stream.partial());
    done(&mut e);
    assert_eq!(e.stream.trace.errors, 3);
    assert!(e.stream.forest.nodes.contains_key("series"));
}
#[test]
fn explicit_submission_snapshot_validation_retry_and_followup() {
    let mut e = scene("subscribe");
    e.stream.model.set("/note", json!("private"));
    assert!(e.last_request.is_none());
    e.action("submit").unwrap();
    assert!(e.confirmation.is_some() && e.busy.is_none());
    e.dismiss();
    assert!(e.last_request.is_none());
    e.action("submit").unwrap();
    e.confirm();
    assert!(e.busy.is_some());
    assert!(e.action("submit").is_err());
    e.confirm();
    done(&mut e);
    assert_eq!(e.state, State::Failed);
    assert!(!e.notice.as_ref().unwrap().ok);
    e.stream.model.set("/email", json!("me@work.test"));
    e.action("submit").unwrap();
    e.stream.model.set("/email", json!("changed@work.test"));
    e.confirm();
    assert_eq!(e.busy.as_ref().unwrap().payload["email"], "me@work.test");
    done(&mut e);
    assert!(e.notice.as_ref().unwrap().ok);
    assert_eq!(e.stream.forest.nodes["invoice"].kind, Kind::Field);
    e.stream.model.set("/invoice", json!("测试公司"));
    e.action("billing").unwrap();
    done(&mut e);
    assert!(
        e.stream.forest.nodes["invoice-result"]
            .text("message")
            .contains("测试公司")
    );
}
#[test]
fn task_action_updates_existing_nodes_and_respects_concurrent_edit() {
    let mut e = scene("tasks");
    e.stream.model.set("/newTask", json!("回访"));
    e.action("add").unwrap();
    e.stream.model.set("/newTask", json!("下一项"));
    done(&mut e);
    assert_eq!(e.stream.model.get("/newTask"), "下一项");
    assert_eq!(e.stream.model.get("/tasks").as_array().unwrap().len(), 6);
    assert_eq!(
        e.stream.forest.nodes["progress"].number("value"),
        Some(33.0)
    );
    e.action("add").unwrap();
    e.interrupt();
    done(&mut e);
    assert_eq!(e.stream.model.get("/tasks").as_array().unwrap().len(), 6);
}
#[test]
fn exercise_every_scene_action_and_second_stage() {
    for (id, actions) in [
        ("revenue", vec!["heading", "analyze"]),
        ("tasks", vec!["save"]),
        ("persona", vec!["follow", "save-reminder"]),
        ("meeting", vec!["assign"]),
        ("monitor", vec!["heading", "check"]),
        ("travel", vec!["estimate", "send"]),
    ] {
        let mut e = scene(id);
        for a in actions {
            e.action(a).unwrap();
            e.confirm();
            done(&mut e);
            assert_eq!(e.state, State::Done, "{id}:{a} {:?}", e.notice);
            assert_eq!(e.stream.trace.errors, 0, "{id}:{a}");
        }
    }
}
#[test]
fn sample_action_advances_in_place_and_alerts_on_limit() {
    let mut e = scene("monitor");
    let count = e.stream.forest.nodes.len();
    for _ in 0..16 {
        e.action("heading").unwrap();
        done(&mut e);
    }
    assert_eq!(count, e.stream.forest.nodes.len());
    assert_eq!(e.stream.forest.nodes["samples"].array("data").len(), 7);
    e.stream.model.set("/threshold", json!(1));
    e.action("check").unwrap();
    done(&mut e);
    assert_eq!(e.state, State::Failed);
}
#[test]
fn revoked_external_leases_cannot_mutate_new_view() {
    let mut e = Engine::default();
    let old = e.begin_external(Owner::Mcp, "Test", true, None).unwrap();
    e.external_chunk(old, b"{").unwrap();
    e.interrupt();
    let new = e.begin_external(Owner::Mcp, "Test", true, None).unwrap();
    assert!(e.external_chunk(old, b"}").is_err());
    assert!(e.end_external(old, true, "").is_err());
    e.external_chunk(new, label("fresh", "yes").as_bytes())
        .unwrap();
    e.end_external(new, true, "").unwrap();
    assert_eq!(e.stream.forest.roots(), ["fresh"]);
    assert_eq!(e.events_after(0)["events"][0]["event"], "cancel");
}

#[test]
fn card_edits_keep_subtrees_and_shared_bindings_and_allow_empty_panels() {
    let mut engine = scene("blank");
    let wire = [
        line("group", None, "row", json!({"cols":2})),
        line("a", Some("group"), "card", json!({"title":"A"})),
        line(
            "local",
            Some("a"),
            "field",
            json!({"label":"A","bind":"/unique"}),
        ),
        line(
            "shared1",
            Some("a"),
            "field",
            json!({"label":"A","bind":"/shared"}),
        ),
        line("b", Some("group"), "card", json!({"title":"B"})),
        line(
            "shared2",
            Some("b"),
            "field",
            json!({"label":"B","bind":"/shared"}),
        ),
        label("end", "完成"),
    ]
    .concat();
    engine.insert(&wire, Origin::Editor).unwrap();
    engine.stream.model.set("/shared", json!("仍在使用"));
    engine.move_card("group", 1).unwrap();
    engine.move_card("b", -1).unwrap();
    assert!(engine.move_card("b", -1).is_err());
    let snapshot = Stream::from_snapshot(
        &engine.stream.forest.snapshot(),
        engine.stream.model.clone(),
    )
    .unwrap();
    assert_eq!(snapshot.forest.roots(), ["end", "group"]);
    assert_eq!(snapshot.forest.children("group"), ["b", "a"]);
    engine.delete_node("a").unwrap();
    assert_eq!(engine.stream.model.get("/shared"), "仍在使用");
    assert!(!engine.stream.model.0.contains_key("/unique"));
    assert_eq!(engine.stream.forest.visible_count(), 4);
    assert!(engine.stream.forest.children("a").is_empty());
    assert!(!engine.stream.forest.export().contains("shared1"));
    engine.delete_node("group").unwrap();
    engine.delete_node("end").unwrap();
    assert!(engine.stream.model.0.is_empty());
    let snapshot =
        Stream::from_snapshot(&engine.stream.forest.snapshot(), Model::default()).unwrap();
    assert_eq!(snapshot.forest.visible_count(), 0);
    assert!(Stream::from_snapshot("  \n", Model::default()).is_err());
}

#[test]
fn scoped_append_avoids_same_id_and_field_collisions_and_stops_after_cancel() {
    let mut e = Engine::default();
    e.clear_for_model("test");
    let wire = [
        line("card", None, "card", json!({"title":"原内容"})),
        line(
            "f",
            Some("card"),
            "field",
            json!({"label":"输入","bind":"/name","value":"默认值"}),
        ),
        line(
            "btn",
            Some("card"),
            "button",
            json!({"actionId":"submit","label":"发送","context":{"name":"@path:/name"}}),
        ),
    ]
    .concat();
    e.insert(&wire, Origin::Editor).unwrap();
    e.stream.model.set("/name", json!("本机草稿"));
    let revision = e.revision;
    let id = e.begin_append().unwrap();
    assert!(e.delete_node("card").is_err());
    assert!(e.move_card("card", 1).is_err());
    let extra = wire + &line("card", None, "card", json!({"title":"追加内容"}));
    for chunk in extra.as_bytes().chunks(11) {
        e.external_chunk(id, chunk).unwrap();
    }
    e.end_external(id, true, "").unwrap();
    assert_eq!(e.revision, revision);
    assert_eq!(e.stream.forest.visible_count(), 6);
    assert_eq!(e.stream.forest.nodes["card"].text("title"), "原内容");
    let root = &e.stream.forest.roots()[1];
    assert_eq!(e.stream.forest.nodes[root].text("title"), "追加内容");
    let button = &e.stream.forest.children(root)[1];
    assert_eq!(
        e.stream.model.resolve(&e.stream.forest.nodes[button])["name"],
        "默认值"
    );
    assert_eq!(e.stream.model.get("/name"), "本机草稿");
    e.begin_append().unwrap();
    e.interrupt();
    let id = e.begin_external(Owner::Model, "", false, None).unwrap();
    e.external_chunk(
        id,
        line("card", None, "card", json!({"title":"普通更新"})).as_bytes(),
    )
    .unwrap();
    e.end_external(id, true, "").unwrap();
    assert_eq!(e.stream.forest.nodes["card"].text("title"), "普通更新");
    assert_eq!(e.stream.forest.roots().len(), 2);
}

fn original_report() -> Engine {
    let mut engine = Engine::default();
    let id = engine
        .begin_external(Owner::Model, "模型", true, None)
        .unwrap();
    let original = line("exam", None, "card", json!({"title":"原成绩表"}))
        + &line(
            "subject",
            Some("exam"),
            "field",
            json!({"label":"科目","bind":"/subject"}),
        )
        + &line("obsolete", Some("exam"), "text", json!({"text":"旧版说明"}));
    engine.external_chunk(id, original.as_bytes()).unwrap();
    engine.end_external(id, true, "").unwrap();
    engine.stream.model.set("/subject", json!("个人草稿"));
    engine
}

#[test]
fn redesign_replaces_the_page_once_after_all_nodes_and_references_are_valid() {
    let mut e = original_report();
    let original = e.stream.forest.snapshot();
    let revision = e.revision;
    let id = e.begin_redesign().unwrap();
    let head = line("exam", None, "card", json!({"title":"学生档案"}))
        + &line(
            "report",
            Some("exam"),
            "table",
            json!({"columns":["科目"],"sourceId":"save","rows":[]}),
        );
    e.external_chunk(id, head.as_bytes()).unwrap();
    assert_eq!(e.stream.forest.snapshot(), original);
    assert_eq!(e.stream.model.get("/subject"), "个人草稿");
    assert_eq!(e.revision, revision);
    assert_eq!(e.response_stream().trace.received, 2);
    assert!(e.response_stream().forest.snapshot().contains("学生档案"));
    assert!(
        e.insert(&label("local", "插入内容"), Origin::Editor)
            .is_err()
    );
    assert!(e.delete_node("exam").is_err());
    let tail = line(
        "subject",
        Some("exam"),
        "field",
        json!({"bind":"/subject","label":"科目","inputType":"select","options":["语文","数学"],"value":"数学"}),
    ) + &line(
        "save",
        Some("exam"),
        "button",
        json!({"label":"保存","actionId":"save_local_form","context":{"科目":"@path:/subject"}}),
    );
    e.external_chunk(id, tail.trim_end().as_bytes()).unwrap();
    assert_eq!(e.stream.forest.snapshot(), original);
    e.end_external(id, true, "").unwrap();
    assert_eq!(e.state, State::Done);
    assert!(!e.has_replacement());
    assert_eq!(e.turn_errors(), 0);
    assert_eq!(e.revision, revision + 1);
    assert_eq!(e.stream.forest.visible_count(), 4);
    assert_eq!(e.stream.model.get("/subject"), "数学");
    assert!(!e.stream.forest.nodes.contains_key("obsolete"));
    assert!(e.stream.forest.issues().is_empty());
    assert!(e.external_chunk(id, original.as_bytes()).is_err());
    let next = e.begin_external(Owner::Model, "", false, None).unwrap();
    e.external_chunk(next, label("next", "普通追问").as_bytes())
        .unwrap();
    e.end_external(next, true, "").unwrap();
    assert_eq!(e.revision, revision + 1);
    assert_eq!(e.stream.forest.visible_count(), 5);
}

#[test]
fn incomplete_or_interrupted_redesign_never_damages_a_working_page() {
    let mut e = original_report();
    let original = e.stream.forest.snapshot();
    let revision = e.revision;
    let valid = line(
        "school",
        None,
        "field",
        json!({"label":"学校","bind":"/school"}),
    );
    for (body, ok, expected) in [
        (
            valid.clone()
                + &line(
                    "bad",
                    None,
                    "table",
                    json!({"columns":["科目"],"rows":[[]]}),
                ),
            true,
            "第 1 行",
        ),
        (
            valid.clone()
                + &line(
                    "report",
                    None,
                    "table",
                    json!({"columns":["科目"],"sourceId":"missing"}),
                ),
            true,
            "数据源 missing",
        ),
        (
            valid.clone()
                + &line(
                    "submit",
                    None,
                    "button",
                    json!({"label":"保存","actionId":"save_local_form","context":{"分数":"@path:/missing"}}),
                ),
            true,
            "分数",
        ),
        (
            valid.clone() + &line("error", None, "error", json!({"message":"缺少必要信息"})),
            true,
            "原页面",
        ),
        (
            label("no", "已重设计，当前无法直接清空已有草稿"),
            true,
            "未收到完整",
        ),
        (valid.clone() + "{\"id\":\"x", false, "网络中断"),
        (String::new(), true, "未收到完整"),
    ] {
        let id = e.begin_redesign().unwrap();
        e.external_chunk(id, body.as_bytes()).unwrap();
        e.end_external(id, ok, if ok { "" } else { "网络中断" })
            .unwrap();
        assert_eq!(e.state, State::Failed);
        assert!(
            e.response_error.as_ref().unwrap().contains(expected),
            "{:?}",
            e.response_error
        );
        assert_eq!(e.revision, revision);
        assert_eq!(e.stream.forest.snapshot(), original);
        assert_eq!(e.stream.model.get("/subject"), "个人草稿");
        assert!(e.response_stream().partial().is_empty());
    }
    let old = e.begin_redesign().unwrap();
    e.external_chunk(old, valid.as_bytes()).unwrap();
    e.interrupt();
    assert_eq!(e.state, State::Stopped);
    assert_eq!(e.stream.forest.snapshot(), original);
    let id = e.begin_external(Owner::Model, "", false, None).unwrap();
    assert!(e.external_chunk(old, valid.as_bytes()).is_err());
    assert!(!e.has_replacement());
    e.external_chunk(id, label("note", "已继续修改原页").as_bytes())
        .unwrap();
    e.end_external(id, true, "").unwrap();
    assert_eq!(e.stream.model.get("/subject"), "个人草稿");
    assert_eq!(e.stream.forest.visible_count(), 4);
    assert_eq!(e.revision, revision);
    assert_eq!(e.turn_errors(), 0);
    assert!(e.response_error.is_none());
}

#[test]
fn a_model_can_correct_its_own_rejected_nodes_before_the_turn_ends() {
    let mut e = original_report();
    let malformed = line(
        "table",
        None,
        "table",
        json!({"columns":["科目"],"rows":[[]]}),
    );
    let fixed = line(
        "table",
        None,
        "table",
        json!({"columns":["科目"],"rows":[["数学"]]}),
    );
    for redesign in [false, true] {
        let revision = e.revision;
        let id = if redesign {
            e.begin_redesign().unwrap()
        } else {
            e.begin_external(Owner::Model, "", false, None).unwrap()
        };
        for _ in 0..2 {
            e.external_chunk(id, malformed.as_bytes()).unwrap();
        }
        assert_eq!(e.turn_errors(), 2);
        e.external_chunk(id, fixed.as_bytes()).unwrap();
        e.end_external(id, true, "").unwrap();
        assert_eq!(e.state, State::Done);
        assert_eq!(e.revision, revision + u64::from(redesign));
        assert!(e.response_error.is_none());
        assert_eq!(e.turn_errors(), 0);
        assert_eq!(e.stream.trace.errors, 2);
        assert_eq!(e.stream.forest.nodes["table"].array("rows")[0][0], "数学");
        assert!(e.stream.forest.iter().all(|n| !n.id.starts_with('~')));
        let reply = e.stream.corrected_transcript().unwrap();
        assert_eq!(reply.lines().count(), 1);
        assert!(reply.contains("数学") && !reply.contains("个人草稿"));
    }
    // Fixing a prior turn must not discount an unrelated new failure.
    let id = e.begin_external(Owner::Model, "", false, None).unwrap();
    e.external_chunk(id, malformed.as_bytes()).unwrap();
    e.end_external(id, true, "").unwrap();
    assert_eq!(e.turn_errors(), 1);
    let id = e.begin_external(Owner::Model, "", false, None).unwrap();
    e.external_chunk(id, fixed.as_bytes()).unwrap();
    e.external_chunk(id, b"not-json\n").unwrap();
    e.end_external(id, true, "").unwrap();
    assert_eq!(e.turn_errors(), 1);
    assert!(e.response_error.is_some());
}
