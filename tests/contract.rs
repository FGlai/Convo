//! The user-facing copy/paste snippets are executable parts of the contract.
use convo::{
    agent,
    runtime::{Engine, Speed, State},
    stream::Origin,
};
use serde_json::{Value, json};
use std::time::Duration;

const PROTOCOL: &str = include_str!("../docs/PROTOCOL.md");

#[test]
fn plugin_guide_can_be_installed_and_extended_verbatim() {
    let guide = include_str!("../docs/PLUGINS.md").replace("\r\n", "\n");
    let file = guide
        .split_once("```json\n")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("readings.convo.json"), file).unwrap();
    let mut engine = Engine::default();
    assert_eq!(engine.stream.plugins.reload(&[dir.path()]), 0);
    for block in guide.split("```ndjson\n").skip(1) {
        engine
            .insert(block.split_once("```").unwrap().0, Origin::Agent)
            .unwrap();
    }
    assert_eq!(engine.stream.trace.errors, 0);
    assert!(engine.stream.forest.issues().is_empty());
    assert_eq!(engine.stream.forest.visible_count(), 8);
    assert_eq!(
        engine.stream.forest.nodes["peak"].text("sourceId"),
        "meter.save"
    );
}

#[test]
fn documentation_form_and_packaged_feedback_submit_explicit_fields_only() {
    let sample = PROTOCOL
        .split_once("```ndjson")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    for (form, button, public, private, expected) in [
        (
            sample,
            "send",
            "/project",
            "/note",
            json!({"project":"public"}),
        ),
        (
            include_str!("../examples/feedback.ndjson"),
            "preview",
            "/feedback/content",
            "/feedback/private",
            json!({"改进方向":"流式渲染","建议":"public"}),
        ),
    ] {
        let mut engine = Engine::default();
        engine.speed = Speed::Instant;
        engine.insert(form, Origin::Editor).unwrap();
        assert_eq!(engine.stream.trace.errors, 0);
        assert!(engine.stream.forest.issues().is_empty());
        engine.stream.model.set(public, json!("public"));
        engine.stream.model.set(private, json!("private-edit"));
        assert!(engine.last_request.is_none());
        engine.action(button).unwrap();
        assert_eq!(
            engine.confirmation.as_ref().unwrap().payload,
            *expected.as_object().unwrap()
        );
        engine.confirm();
        engine.advance(Duration::from_secs(1));
        assert_eq!(engine.state, State::Done);
        assert!(engine.stream.forest.nodes.contains_key("echo-data"));
        assert!(!engine.stream.forest.export().contains("private-edit"));
        assert!(!engine.snapshot(true).to_string().contains("private-edit"));
    }
}

#[test]
fn documentation_rpc_sequence_can_be_copied_verbatim() {
    let mut engine = Engine::default();
    let mut calls = 0;
    for line in PROTOCOL.lines().filter(|row| row.starts_with("| `ui_")) {
        let mut inline = line.split('`');
        let name = inline.nth(1).unwrap();
        let Some(raw) = inline.nth(1).filter(|s| s.starts_with('{')) else {
            continue;
        };
        let args: Value = serde_json::from_str(raw).unwrap();
        let result = agent::call(&mut engine, name, &args).unwrap();
        assert_eq!(result["errors"], 0);
        calls += 1;
    }
    assert_eq!(calls, 5);
    assert_eq!(engine.stream.forest.visible_count(), 1);
    assert_eq!(engine.stream.forest.nodes["p"].number("value"), Some(85.0));
    assert_eq!(engine.state, State::Done);
}
