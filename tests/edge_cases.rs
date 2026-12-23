//! Invariants at local edit, untrusted input and transport boundaries.
use convo::{
    catalog::SCENES,
    protocol::Node,
    runtime::{Engine, Owner, Speed, State},
    stream::{MAX_LINE, MAX_NODES, Origin, Stream},
};
use serde_json::json;
use std::time::Duration;

#[test]
fn desktop_and_browser_share_a_malformed_node_corpus() {
    let invalid = include_str!("invalid.ndjson");
    let mut stream = Stream::default();
    stream.append(invalid, Origin::Editor);
    for line in &stream.trace.lines {
        assert!(line.error.is_some(), "Unexpectedly valid: {}", line.raw);
    }
    assert_eq!(stream.trace.errors, invalid.lines().count() as u64);
    assert!(stream.model.0.is_empty());
    stream.append(
        r#"{"id":"ok","type":"text","props":{"text":"still here"}}"#,
        Origin::Editor,
    );
    assert_eq!(stream.forest.visible_count(), invalid.lines().count() + 1);
}

#[test]
fn validation_at_the_wire_boundary() {
    for data in [
        json!(["a",null,"text",{"text":"no positional structures"}]),
        json!({"id":"x","type":"field","props":{"label":"x","bind":"/test","inputType":7}}),
        json!({"id":"x","type":"field","props":{"label":"x","bind":"/test","value":{"bad":"a"}}}),
        json!({"id":"x","type":"field","props":{"label":"x","bind":"/test","inputType":"select","options":["a","b"],"value":"z"}}),
        json!({"id":"x","type":"toggle","props":{"label":"x","bind":"/test","value":0}}),
        json!({"id":"x","type":"text","props":{"text":"abc","actionLabel":"send"}}),
        json!({"id":"x","type":"button","props":{"label":"ok","actionId":"a","confirm":{}}}),
        json!({"id":"x","type":"chart","props":{"data":[{"label":"x","value":1e35}]}}),
        json!({"id":"x","type":"table","props":{"columns":["a"],"rows":[[{}]]}}),
        json!({"id":"x","type":"field","props":{"bind":" @command:../x","label":"x"}}),
    ] {
        assert!(Node::parse(&data.to_string()).is_err(), "{data}")
    }
}

#[test]
fn failure_reason_survives_the_toast_and_is_cleared_by_new_work() {
    let mut e = Engine::default();
    let first = e.begin_external(Owner::Model, "m", true, None).unwrap();
    e.end_external(first, false, "HTTP 503").unwrap();
    assert_eq!(e.notice.take().unwrap().text, "HTTP 503");
    assert_eq!(e.response_error.as_deref(), Some("HTTP 503"));
    let retry = e.begin_external(Owner::Model, "m", true, None).unwrap();
    assert!(e.response_error.is_none());
    assert!(e.end_external(first, false, "late").is_err());
    e.external_chunk(retry, br#"{"id":"v","type":"text","props":{"text":"ok"}}"#)
        .unwrap();
    e.end_external(retry, true, "").unwrap();
    assert!(e.response_error.is_none());
    assert_eq!(e.state, State::Done);
}

#[test]
fn legacy_paths_and_input_alias_resolve_the_same_draft() {
    let mut e = Engine::default();
    e.insert(r#"{"id":"a","type":"input","props":{"label":"name","bind":" @command:person/name","value":"Xia"}}
{"id":"b","type":"button","props":{"label":"submit","actionId":"echo","context":{"username":"@path:/person/name"}}}"#,Origin::Editor).unwrap();
    assert_eq!(e.stream.model.get("/person/name"), "Xia");
    e.stream.model.set(" @command:person/name", json!("姓名"));
    e.action("b").unwrap();
    assert_eq!(e.busy.unwrap().payload["username"], "姓名");
}

#[test]
fn edit_boundaries_resolve_only_completed_forests() {
    let orphan = r#"{"id":"c","type":"text","parentId":"p","props":{"text":"子节点"}}"#;
    let mut e = Engine::default();
    e.insert(orphan, Origin::Editor).unwrap();
    assert_eq!(e.stream.forest.visible_count(), 2);
    assert_eq!(e.stream.trace.errors, 1);
    assert!(e.stream.forest.nodes["c"].parent_id.is_none());
    let id = e.begin_external(Owner::Mcp, "agent", true, None).unwrap();
    e.external_chunk(id, format!("{orphan}\n{{\"id\":").as_bytes())
        .unwrap();
    e.inject_faults();
    assert_eq!(e.stream.partial(), "{\"id\":");
    assert_eq!(e.stream.forest.visible_count(), 4);
    e.external_chunk(id, br#""p","type":"card","props":{}}"#)
        .unwrap();
    e.end_external(id, true, "").unwrap();
    assert_eq!(e.stream.trace.errors, 3);
    assert_eq!(e.stream.forest.children("p"), ["c"]);
}

#[test]
fn complete_error_line_survives_failure_but_truncated_tail_does_not() {
    let mut e = Engine::default();
    let id = e.begin_external(Owner::Mcp, "agent", true, None).unwrap();
    e.external_chunk(
        id,
        br#"{"id":"msg","type":"alert","props":{"message":"retry"}}"#,
    )
    .unwrap();
    assert!(e.stream.forest.nodes.is_empty());
    e.end_external(id, false, "failed").unwrap();
    assert_eq!(e.state, State::Failed);
    assert_eq!(e.stream.forest.nodes["msg"].text("message"), "retry");
    let id = e.begin_external(Owner::Mcp, "agent", false, None).unwrap();
    e.external_chunk(
        id,
        br#"{"id":"msg","type":"alert","props":{"message":"truncate"#,
    )
    .unwrap();
    e.end_external(id, false, "failed").unwrap();
    assert!(!e.stream.in_line());
    assert_eq!(e.stream.forest.nodes.len(), 1);
    assert_eq!(e.stream.trace.received, 1);
}

#[test]
fn model_failure_and_empty_generation_are_not_reported_as_success() {
    let mut e = Engine::default();
    for source in ["", "   \n", "invalid\ninvalid", "{\"id\":\"bad\"}"] {
        let id = e.begin_external(Owner::Model, "test", true, None).unwrap();
        e.external_chunk(id, source.as_bytes()).unwrap();
        e.end_external(id, true, "").unwrap();
        assert_eq!(e.state, State::Failed);
        assert!(!e.notice.as_ref().unwrap().ok);
    }
    let id = e.begin_external(Owner::Model, "test", true, None).unwrap();
    e.external_chunk(
        id,
        b"invalid\n{\"id\":\"x\",\"type\":\"text\",\"props\":{\"text\":\"ok\"}}",
    )
    .unwrap();
    e.end_external(id, true, "").unwrap();
    assert_eq!(e.state, State::Done);
    assert_eq!(e.stream.trace.errors, 1);
    assert!(e.first_node.is_some());
}

#[test]
fn concurrent_local_faults_do_not_change_action_outcome() {
    let mut e = Engine::demo(0, Speed::Instant);
    e.action("heading").unwrap();
    e.inject_faults();
    e.advance(Duration::from_secs(2));
    assert_eq!(e.state, State::Done);
    assert!(e.notice.unwrap().ok);
    assert_eq!(e.stream.trace.errors, 3);
    assert!(e.stream.forest.nodes.contains_key("brief"));
}

#[test]
fn randomized_packet_schedules_equal_contiguous_input() {
    let text = SCENES
        .iter()
        .map(|s| s.ndjson())
        .collect::<Vec<_>>()
        .join("\n");
    let mut expected = Stream::default();
    expected.append(&text, Origin::Agent);
    let baseline = expected.forest.export();
    for seed in 1..=120u32 {
        let mut rng = seed;
        let mut stream = Stream::default();
        let mut cursor = 0;
        while cursor < text.len() {
            rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
            let next = text.len().min(cursor + 1 + ((rng >> 16) as usize) % 257);
            stream.push(&text.as_bytes()[cursor..next], Origin::Agent);
            cursor = next;
        }
        stream.finish(Origin::Agent);
        assert_eq!(stream.forest.export(), baseline, "seed {seed}");
        assert_eq!(stream.trace.errors, expected.trace.errors);
        assert_eq!(stream.trace.chars, text.chars().count() as u64);
        assert_eq!(stream.model, expected.model);
    }
}

#[test]
fn hostile_bytes_recover_at_the_following_newline() {
    let mut s = Stream::default();
    for j in 0..256usize {
        s.push(&[b'{', j as u8, b'\n'], Origin::Agent);
        let record = json!({"id":"a","type":"metric","props":{"label":"n","value":j}});
        s.push(format!("{record}\n").as_bytes(), Origin::Agent);
        assert_eq!(s.forest.nodes["a"].number("value"), Some(j as f64));
    }
    assert_eq!(s.trace.errors, 256);
    assert_eq!(s.trace.received, 512);
}

#[test]
fn line_memory_trace_and_rolling_bindings_remain_bounded() {
    let mut s = Stream::default();
    for n in 0..(MAX_NODES + 90) {
        s.append(&json!({"id":"same","type":"field","props":{"label":"name","bind":format!("/field-{n}")}}).to_string(),Origin::Agent);
    }
    assert_eq!(s.model.0.len(), MAX_NODES);
    assert_eq!(s.trace.errors, 90);
    for _ in 0..40 {
        s.append(&"a".repeat(MAX_LINE + 1), Origin::Agent)
    }
    assert!(s.trace.text().len() <= 2 * 1024 * 1024 + 600);
    assert!(s.partial().is_empty());
}
