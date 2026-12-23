//! The continuously updating chart is a local producer of the same NDJSON
//! bytes an agent would send. All control flow stays outside the renderer.
use convo::{
    catalog::SCENES,
    runtime::{Engine, Speed, State},
};
use serde_json::json;
use std::time::Duration;

fn index(name: &str) -> usize {
    SCENES.iter().position(|s| s.id == name).unwrap()
}

#[test]
fn watch_requires_an_idle_monitor_and_owns_one_stream() {
    let mut e = Engine::demo(index("revenue"), Speed::Instant);
    assert!(e.start_monitor().is_err());
    let mut e = Engine::demo(index("monitor"), Speed::Slow);
    assert!(e.start_monitor().is_err());
    e.advance(Duration::from_secs(60));
    let lease = e.start_monitor().unwrap();
    assert!(e.start_monitor().is_err());
    assert_eq!(e.external_id(), Some(lease));
    assert!(e.can_stop());
    e.interrupt();
    let next = e.start_monitor().unwrap();
    assert_ne!(next, lease);
    assert!(e.next_sample(lease).is_err());
    assert!(e.external_chunk(lease, b"{}\n").is_err());
    assert_eq!(e.external_id(), Some(next));
}

#[test]
fn fragmented_watch_bounds_chart_size_and_never_sends_local_edits() {
    let mut e = Engine::demo(index("monitor"), Speed::Instant);
    let lease = e.start_monitor().unwrap();
    for t in 1..=100 {
        let data = e.next_sample(lease).unwrap();
        for chunk in data.as_bytes().chunks(t % 23 + 1) {
            e.external_chunk(lease, chunk).unwrap();
        }
        if t == 4 {
            e.stream.model.set("/threshold", json!(321));
        } else if t > 4 {
            assert_eq!(e.stream.model.get("/threshold"), 321);
        }
        let points = e.stream.forest.nodes["samples"].array("data");
        assert_eq!(points.len(), 7);
        let v = 140 + (t * 37) % 104;
        assert_eq!(points[6]["value"], v);
        assert_eq!(
            e.stream.forest.nodes["p95"].text("value"),
            format!("{v} ms")
        );
        assert_eq!(e.stream.forest.visible_count(), 13);
        assert_eq!(e.stream.trace.received, 13 + t as u64 * 3);
        assert_eq!(e.stream.trace.errors, 0);
        assert!(e.last_request.is_none() && e.busy.is_none() && e.events.is_empty());
        assert!(!e.stream.in_line());
    }
}

#[test]
fn interrupted_monitor_drops_half_line_and_keeps_last_complete_chart() {
    let mut e = Engine::demo(index("monitor"), Speed::Instant);
    let lease = e.start_monitor().unwrap();
    let lines = e.next_sample(lease).unwrap();
    e.external_chunk(lease, lines.as_bytes()).unwrap();
    let partial = e.next_sample(lease).unwrap();
    e.external_chunk(lease, &partial.as_bytes()[..37]).unwrap();
    assert!(e.stream.in_line());
    e.interrupt();
    assert!(!e.stream.in_line());
    assert_eq!(e.state, State::Stopped);
    assert_eq!(e.stream.trace.received, 16);
    assert_eq!(
        e.stream.forest.nodes["samples"].array("data")[6]["label"],
        "10:35"
    );
    let next = e.start_monitor().unwrap();
    e.play_scene(index("blank"));
    assert!(e.external_chunk(next, lines.as_bytes()).is_err());
    assert!(e.next_sample(next).is_err());
    assert!(e.start_monitor().is_err());
    assert_eq!(e.stream.forest.visible_count(), 0);
    assert_eq!(e.stream.trace.errors, 0);
}

#[test]
fn explicit_threshold_action_takes_over_from_watch_and_uses_latest_draft() {
    let mut e = Engine::demo(index("monitor"), Speed::Instant);
    let id = e.start_monitor().unwrap();
    let lines = e.next_sample(id).unwrap();
    e.external_chunk(id, lines.as_bytes()).unwrap();
    e.stream.model.set("/threshold", json!(155));
    e.action("check").unwrap();
    assert!(e.start_monitor().is_err());
    assert!(e.external_chunk(id, lines.as_bytes()).is_err());
    assert_eq!(e.busy.as_ref().unwrap().payload["limit"], 155);
    e.advance(Duration::from_secs(1));
    assert_eq!(e.state, State::Failed);
    assert_eq!(e.stream.trace.errors, 0);
    assert!(
        e.stream.forest.nodes["result"]
            .text("message")
            .contains("177")
    );
    let next = e.start_monitor().unwrap();
    assert_ne!(next, id);
}
