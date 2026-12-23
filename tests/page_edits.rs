use convo::{
    model::Dialog,
    runtime::{Engine, Owner, State},
    stream::{Origin, Stream},
};
use serde_json::json;

const PAGE: &str = r#"{"id":"market","type":"card","props":{"title":"A股大盘监控"}}
{"id":"sector","parentId":"market","type":"card","props":{"title":"板块风向标"}}
{"id":"sectorSource","parentId":"sector","type":"text","props":{"text":"来源：公开行情快照，仅供参考"}}
{"id":"trend","parentId":"market","type":"table","props":{"columns":["指数","涨幅"],"rows":[["上证",1.5]]}}
{"id":"price","parentId":"market","type":"metric","props":{"label":"均值","sourceId":"trend","column":"涨幅","aggregate":"average"}}
{"id":"alert","parentId":"sector","type":"field","props":{"label":"预警阈值","bind":"/level"}}
{"id":"save","parentId":"market","type":"button","props":{"label":"添加预警","actionId":"save_local_form","context":{"阈值":"@path:/level"}}}"#;

fn market() -> (Engine, Dialog) {
    let mut engine = Engine::default();
    let mut dialog = Dialog::default();
    let lease = engine
        .begin_external(Owner::Model, "行情", true, None)
        .unwrap();
    engine.external_chunk(lease, PAGE.as_bytes()).unwrap();
    engine.end_external(lease, true, "").unwrap();
    assert_eq!(engine.turn_errors(), 0);
    dialog.remember_edits(&engine.stream, 0);
    engine.stream.model.set("/level", json!("不发送的预警值"));
    (engine, dialog)
}

fn edit(engine: &mut Engine, dialog: &Dialog, prompt: &str) -> u64 {
    let lease = engine
        .begin_external(Owner::Model, "", false, None)
        .unwrap();
    let scope = dialog.clone().page_edits(&engine.stream, prompt);
    engine.enable_page_edits(scope);
    lease
}

#[test]
fn market_followups_remove_explanations_but_keep_the_tool() {
    let (mut engine, dialog) = market();
    let revision = engine.revision;
    let lease = edit(&mut engine, &dialog, "数据会定时刷新么？");
    let answer = r#"{"id":"reply-abcd","type":"text","props":{"variant":"agent","text":"目前不会自动刷新"}}"#;
    engine.external_chunk(lease, answer.as_bytes()).unwrap();
    engine.end_external(lease, true, "").unwrap();
    assert_eq!(engine.stream.forest.visible_count(), 7);
    assert_eq!(
        engine.stream.turn_nodes().next().unwrap().text("text"),
        "目前不会自动刷新"
    );
    let lease = edit(&mut engine, &dialog, "这些多的文字去掉");
    let change = r#"{"id":"market","type":"card","props":{"title":"大盘"}}
{"id":"sectorSource","type":"text","props":{"text":""}}
"#;
    for chunk in change.as_bytes().chunks(3) {
        engine.external_chunk(lease, chunk).unwrap();
    }
    assert!(engine.stream.forest.nodes.contains_key("sectorSource"));
    engine.end_external(lease, true, "").unwrap();
    assert_eq!(engine.stream.trace.errors, 0);
    assert_eq!(engine.stream.edit_summary().unwrap(), "已移除 1 个组件");
    assert_eq!(engine.state, State::Done);
    assert_eq!(engine.revision, revision);
    assert!(!engine.stream.forest.snapshot().contains("sectorSource"));
    assert!(!engine.stream.forest.snapshot().contains("自动刷新"));
    assert_eq!(engine.stream.forest.nodes["market"].text("title"), "大盘");
    assert_eq!(engine.stream.model.get("/level"), "不发送的预警值");
    assert!(engine.stream.forest.issues().is_empty());
}

#[test]
fn moving_fields_before_pruning_a_section_preserves_order_and_bindings() {
    let (mut engine, mut dialog) = market();
    let lease = edit(&mut engine, &dialog, "重构，保留预警，移除板块");
    let change = r#"{"id":"sector","type":"remove","props":{}}
{"id":"alert","type":"move","parentId":"rules","props":{}}
{"id":"rules","type":"card","parentId":"market","props":{"title":"预警设置"}}
{"id":"rules","type":"move","parentId":"market","props":{"beforeId":"trend"}}"#;
    engine.external_chunk(lease, change.as_bytes()).unwrap();
    engine.end_external(lease, true, "").unwrap();
    assert_eq!(engine.turn_errors(), 0);
    let restored = Stream::from_snapshot(
        &engine.stream.forest.snapshot(),
        engine.stream.model.clone(),
    )
    .unwrap();
    assert_eq!(
        restored.forest.children("market"),
        ["rules", "trend", "price", "save"]
    );
    assert_eq!(restored.forest.children("rules"), ["alert"]);
    assert_eq!(restored.model.get("/level"), "不发送的预警值");
    assert!(!restored.forest.nodes.contains_key("sectorSource"));
    assert!(!restored.forest.nodes.contains_key("sector"));
    assert!(restored.forest.issues().is_empty());
    dialog.remember_edits(&engine.stream, 0);
    let lease = edit(&mut engine, &dialog, "预警阈值放回顶层");
    engine
        .external_chunk(lease, br#"{"id":"alert","type":"move","parentId":null}"#)
        .unwrap();
    engine.end_external(lease, true, "").unwrap();
    assert_eq!(engine.turn_errors(), 0);
    assert_eq!(engine.stream.forest.nodes["alert"].parent_id, None);
}

#[test]
fn bad_moves_broken_sources_and_unapproved_subtrees_do_not_apply() {
    for change in [
        r#"{"op":"remove","id":"trend"}"#,
        r#"{"op":"remove","id":"alert"}"#,
        r#"{"op":"remove","id":"market"}"#,
        r#"{"op":"remove","id":"private"}"#,
        r#"{"op":"move","id":"market","parentId":"sector"}"#,
        r#"{"id":"price","type":"move","parentId":"market","props":{"beforeId":"missing"}}"#,
    ] {
        let (mut engine, dialog) = market();
        engine
            .insert(
                r#"{"id":"private","parentId":"market","type":"text","props":{"text":"本机说明"}}"#,
                Origin::Editor,
            )
            .unwrap();
        let before = engine.stream.forest.snapshot();
        let lease = edit(&mut engine, &dialog, "调整布局");
        let payload = format!("{{\"op\":\"remove\",\"id\":\"sectorSource\"}}\n{change}");
        engine.external_chunk(lease, payload.as_bytes()).unwrap();
        engine.end_external(lease, true, "").unwrap();
        assert!(engine.response_error.is_some(), "{change}");
        assert_eq!(engine.stream.forest.snapshot(), before);
        assert!(engine.stream.edit_summary().is_none());
    }
}

#[test]
fn cancelling_disconnect_and_non_prompt_sources_cannot_delete() {
    let (mut engine, dialog) = market();
    let before = engine.stream.forest.snapshot();
    let change = "{\"id\":\"sectorSource\",\"type\":\"remove\",\"props\":{}}\n";
    let lease = edit(&mut engine, &dialog, "删掉来源");
    engine.external_chunk(lease, change.as_bytes()).unwrap();
    engine.interrupt();
    assert_eq!(engine.stream.forest.snapshot(), before);
    let lease = edit(&mut engine, &dialog, "删掉来源");
    engine.external_chunk(lease, change.as_bytes()).unwrap();
    engine.end_external(lease, false, "网络错误").unwrap();
    assert_eq!(engine.stream.forest.snapshot(), before);
    let lease = engine.begin_append().unwrap();
    engine.enable_page_edits(dialog.clone().page_edits(&engine.stream, "删掉来源"));
    engine.external_chunk(lease, change.as_bytes()).unwrap();
    engine.end_external(lease, true, "").unwrap();
    assert_eq!(engine.stream.forest.snapshot(), before);
    engine.insert(change, Origin::Editor).unwrap();
    assert_eq!(engine.stream.forest.snapshot(), before);
    let lease = edit(&mut engine, &dialog, "删掉来源");
    engine.external_chunk(lease, change.as_bytes()).unwrap();
    engine
        .insert(
            r#"{"id":"sectorSource","type":"text","props":{"text":"本机重写"}}"#,
            Origin::Editor,
        )
        .unwrap();
    engine.end_external(lease, true, "").unwrap();
    assert_eq!(
        engine.stream.forest.nodes["sectorSource"].text("text"),
        "本机重写"
    );
}

#[test]
fn old_validation_card_is_retired_when_its_target_is_removed() {
    let (mut engine, mut dialog) = market();
    let lease = edit(&mut engine, &dialog, "更新来源");
    engine
        .external_chunk(lease, br#"{"id":"sectorSource","type":"text","props":{}}"#)
        .unwrap();
    engine.end_external(lease, true, "").unwrap();
    assert_eq!(engine.turn_errors(), 1);
    assert_eq!(engine.stream.forest.visible_count(), 8);
    dialog.remember_edits(&engine.stream, 1);
    let lease = edit(&mut engine, &dialog, "来源去掉");
    engine
        .external_chunk(lease, br#"{"id":"sectorSource","type":"text","props":{}}"#)
        .unwrap();
    engine.end_external(lease, true, "").unwrap();
    assert_eq!(engine.turn_errors(), 0);
    assert_eq!(engine.stream.forest.visible_count(), 6);
    assert_eq!(engine.stream.trace.errors, 1);
    assert!(!engine.stream.forest.nodes.contains_key("sectorSource"));
}

#[test]
fn explicit_text_requests_and_answers_about_a_tool_have_different_destinations() {
    let (mut engine, dialog) = market();
    let line =
        r#"{"id":"answer","parentId":"market","type":"text","props":{"text":"每次需手动刷新"}}"#;
    let lease = edit(&mut engine, &dialog, "数据会定时刷新么？");
    engine.external_chunk(lease, line.as_bytes()).unwrap();
    engine.end_external(lease, true, "").unwrap();
    assert_eq!(engine.stream.forest.visible_count(), 7);
    assert_eq!(
        engine.stream.turn_nodes().next().unwrap().text("text"),
        "每次需手动刷新"
    );
    let lease = edit(&mut engine, &dialog, "能加上刷新方式的说明吗？");
    engine.external_chunk(lease, line.as_bytes()).unwrap();
    engine.end_external(lease, true, "").unwrap();
    assert_eq!(engine.stream.forest.visible_count(), 8);
    assert!(engine.stream.forest.nodes.contains_key("answer"));
}

#[test]
fn replacing_a_deleted_id_in_one_response_keeps_the_latest_definition() {
    let (mut engine, dialog) = market();
    let lease = edit(&mut engine, &dialog, "把来源说明删掉，换成一句话");
    let change = r#"{"id":"sectorSource","type":"remove","props":{}}
{"id":"sectorSource","type":"text","parentId":"sector","props":{"text":"行情快照"}}"#;
    engine.external_chunk(lease, change.as_bytes()).unwrap();
    engine.end_external(lease, true, "").unwrap();
    assert_eq!(engine.turn_errors(), 0);
    assert_eq!(
        engine.stream.forest.nodes["sectorSource"].text("text"),
        "行情快照"
    );
}

#[test]
fn switching_tabs_preserves_per_page_state_and_invalidates_old_streams() {
    let (mut engine, dialog) = market();
    let mut other = Engine::default();
    other.clear_for_model("另一个页面");
    engine.allowed_tools = vec!["local-tool".into()];
    let previous = engine.epoch;
    let revision = engine.revision;
    engine.exchange_page(&mut other);
    assert!(engine.epoch > previous && engine.revision > revision);
    assert_eq!(engine.allowed_tools, ["local-tool"]);
    assert!(engine.stream.forest.nodes.is_empty());
    let lease = engine
        .begin_external(Owner::Model, "", false, None)
        .unwrap();
    engine
        .external_chunk(
            lease,
            br#"{"id":"other","type":"text","props":{"text":"other"}}"#,
        )
        .unwrap();
    engine.end_external(lease, true, "").unwrap();
    engine.exchange_page(&mut other);
    let active = edit(&mut engine, &dialog, "精简来源");
    assert!(active > lease);
    assert!(engine.external_chunk(lease, b"stale").is_err());
    engine
        .external_chunk(active, br#"{"op":"remove","id":"sectorSource"}"#)
        .unwrap();
    engine.end_external(active, true, "").unwrap();
    assert_eq!(engine.stream.model.get("/level"), "不发送的预警值");
    assert_eq!(engine.stream.forest.visible_count(), 6);
    assert_eq!(other.stream.forest.visible_count(), 1);
    assert!(!other.stream.forest.nodes.contains_key("market"));
}
