use convo::stream::{Origin, Stream};

#[test]
fn readable_history_preserves_revisions_without_adding_nodes() {
    let mut stream = Stream::default();
    let first = r#"{"id":"task","type":"progress","props":{"label":"准备","value":25}}"#;
    let second = r#"{"id":"task","type":"progress","props":{"label":"完成","value":100}}"#;
    let source = format!("{first}\n{second}\n");
    for byte in source.as_bytes() {
        stream.push(std::slice::from_ref(byte), Origin::Agent);
    }
    assert_eq!(stream.forest.visible_count(), 1);
    assert_eq!(stream.trace.text(), source);
    assert_eq!(stream.trace.lines[0].caption.as_ref(), "准备 · 25%");
    assert_eq!(stream.trace.lines[1].caption.as_ref(), "完成 · 100%");
}

#[test]
fn malformed_and_partial_lines_do_not_become_completed_captions() {
    let mut stream = Stream::default();
    stream.push(b"not JSON\n", Origin::Agent);
    stream.push(
        br#"{"id":"last","type":"text","props":{"text":"unfinished"#,
        Origin::Agent,
    );
    assert_eq!(stream.trace.lines.len(), 1);
    assert_eq!(
        stream.trace.lines[0].error.as_deref(),
        Some(stream.trace.lines[0].caption.as_ref())
    );
    assert!(stream.partial().ends_with("unfinished"));
    stream.discard_partial();
    assert_eq!(stream.trace.received, 1);
}
