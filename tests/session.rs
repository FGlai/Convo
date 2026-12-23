//! Regression cases for a local tool used repeatedly by one person.
use convo::{
    agent::call,
    protocol::Node,
    runtime::{Engine, Owner, State},
    stream::Origin,
};
use serde_json::{Value, json};

fn session() -> Engine {
    let mut engine = Engine::default();
    engine.owner = Owner::Mcp;
    engine
}

fn request(engine: &mut Engine, name: &str, args: Value) -> Value {
    call(engine, name, &args).unwrap()
}

fn rejected(engine: &mut Engine, name: &str, args: Value) {
    let before = engine.snapshot(true);
    let fields = engine.stream.model.clone();
    assert!(call(engine, name, &args).is_err());
    assert_eq!(before, engine.snapshot(true));
    assert_eq!(fields, engine.stream.model);
}

const TIME: &str = r#"{"id":"date","parentId":"log","type":"field","props":{"label":"日期","bind":"/date","inputType":"date","autoFill":"today"}}
{"id":"minutes","parentId":"log","type":"field","props":{"label":"分钟","bind":"/minutes","inputType":"number","integer":true,"min":1,"max":1440}}
{"id":"subject","parentId":"log","type":"field","props":{"label":"内容","bind":"/subject"}}
{"id":"write","parentId":"log","type":"button","props":{"label":"记录专注","actionId":"save_local_form","required":["时长","内容"],"clearAfterSave":["内容","时长"],"context":{"内容":"@path:/subject","时长":"@path:/minutes","日期":"@path:/date"}}}
"#;
const CARD: &str = r#"{"id":"log","type":"card","props":{"title":"专注日志"}}"#;

#[test]
fn lost_ack_gap_partial_eof_and_late_reply_do_not_duplicate_a_personal_log() {
    let mut e = session();
    let open = request(&mut e, "ui_begin", json!({"ordered":true}));
    let id = &open["streamId"];
    assert_eq!(open["nextSeq"], 1);
    let first = json!({"streamId":id,"seq":1,"chunk":TIME});
    let ack = request(&mut e, "ui_push", first.clone());
    assert_eq!(
        (ack["pendingNodes"].as_u64(), ack["nodeCount"].as_u64()),
        (Some(4), Some(0))
    );
    assert!(e.action("write").is_err());
    assert_eq!(request(&mut e, "ui_push", first), ack);
    for bad in [
        json!({"streamId":id,"seq":3,"chunk":CARD}),
        json!({"streamId":id,"seq":1,"chunk":CARD}),
        json!({"streamId":id,"chunk":CARD}),
    ] {
        rejected(&mut e, "ui_push", bad);
    }
    let ack = request(
        &mut e,
        "ui_push",
        json!({"streamId":id,"seq":2,"chunk":&CARD[..15]}),
    );
    assert_eq!(ack["partial"], true);
    rejected(&mut e, "ui_end", json!({"streamId":id,"lastSeq":3}));
    rejected(&mut e, "ui_end", json!({"streamId":id}));
    request(
        &mut e,
        "ui_push",
        json!({"streamId":id,"seq":3,"chunk":&CARD[15..]}),
    );
    let done = request(&mut e, "ui_end", json!({"streamId":id,"lastSeq":3}));
    assert_eq!(done["received"], 5);
    assert_eq!(done["nodeCount"], 5);
    assert_eq!(done["pendingNodes"], 0);
    assert_eq!(done["errors"], 0);
    assert!(done["nextSeq"].is_null());
    rejected(
        &mut e,
        "ui_push",
        json!({"streamId":id,"seq":4,"chunk":TIME}),
    );
    rejected(&mut e, "ui_end", json!({"streamId":id,"lastSeq":3}));
}

#[test]
fn pending_confirmations_and_committing_local_data_cannot_be_hijacked_by_the_agent() {
    let mut e = session();
    request(
        &mut e,
        "ui_present",
        json!({"ndjson":format!("{TIME}{CARD}")}),
    );
    e.stream.model.set("/subject", json!("自学摄影"));
    let date = e.stream.model.get("/date").clone();
    assert!(convo::protocol::valid_calendar_value(
        "date",
        date.as_str().unwrap()
    ));
    for invalid in [0., 24.5, 1441.] {
        e.stream.model.set("/minutes", json!(invalid));
        assert!(e.action("write").is_err());
    }
    e.stream.model.set("/minutes", json!(45));
    e.action("write").unwrap();
    assert_eq!(e.snapshot(false)["awaitingConfirmation"], true);
    assert_eq!(e.snapshot(false)["waitingFor"], "confirmation");
    assert!(e.insert(CARD, Origin::Editor).is_err());
    rejected(&mut e, "ui_begin", json!({}));
    e.dismiss();
    assert!(e.busy.is_none() && e.events.is_empty());
    e.action("write").unwrap();
    e.confirm();
    let req = e.busy.clone().unwrap();
    assert!(e.snapshot(true)["requestId"].is_null());
    assert_eq!(e.snapshot(false)["waitingFor"], "localSave");
    assert!(!e.snapshot(true).to_string().contains("自学摄影"));
    rejected(&mut e, "ui_begin", json!({"requestId":req.request_id}));
    rejected(&mut e, "ui_cancel", json!({"requestId":req.request_id}));
    e.interrupt();
    assert!(e.saving_locally() && e.events.is_empty());
    e.stream.model.set("/subject", json!("第二次输入"));
    assert!(e.finish_local_form(req.request_id, true));
    assert!(!e.finish_local_form(req.request_id, true));
    let changed = req.reset_after_save(&e.stream.forest, &e.stream.model);
    assert_eq!(changed.0.len(), 1);
    assert_eq!(changed.get("/minutes"), "");
    assert_eq!(e.stream.model.get("/date"), &date);
    assert_eq!(
        req.local_form_fields(&e.stream.forest.nodes["write"])
            .get("/subject"),
        "自学摄影"
    );
    assert!(e.events.is_empty());
}

#[test]
fn delayed_prompts_old_event_cursors_and_cancelled_fragment_sequences_resynchronize() {
    let mut e = session();
    for i in 1..=72 {
        e.request_prompt(&format!("第 {i} 天的阅读记录")).unwrap();
    }
    let events = e.events_after(4);
    assert_eq!(events["missed"], 4);
    assert_eq!(events["cursor"], 72);
    assert_eq!(events["oldest"], 9);
    assert_eq!(events["events"][63]["epoch"], 0);
    assert_eq!(e.events_after(73)["reset"], true);
    rejected(&mut e, "ui_present", json!({"promptSeq":71,"ndjson":CARD}));
    let open = request(
        &mut e,
        "ui_begin",
        json!({"promptSeq":72,"ifEpoch":0,"ordered":true}),
    );
    let id = &open["streamId"];
    request(
        &mut e,
        "ui_push",
        json!({"streamId":id,"seq":1,"chunk":format!("{CARD}\n{{\"id\":")}),
    );
    let stopped = request(&mut e, "ui_cancel", json!({"streamId":id}));
    assert_eq!(stopped["partial"], false);
    assert_eq!(stopped["state"], "stopped");
    assert_eq!(stopped["nodeCount"], 1);
    assert_eq!(e.events_after(72)["events"][0]["event"], "cancel");
    rejected(&mut e, "ui_present", json!({"promptSeq":72,"ndjson":TIME}));
    rejected(
        &mut e,
        "ui_present",
        json!({"ifEpoch":open["epoch"],"ndjson":TIME}),
    );
    let new = request(
        &mut e,
        "ui_begin",
        json!({"mode":"append","ifEpoch":stopped["epoch"]}),
    );
    rejected(
        &mut e,
        "ui_push",
        json!({"streamId":id,"seq":2,"chunk":"old"}),
    );
    rejected(
        &mut e,
        "ui_push",
        json!({"streamId":new["streamId"],"seq":1,"chunk":TIME}),
    );
    request(
        &mut e,
        "ui_push",
        json!({"streamId":new["streamId"],"chunk":TIME}),
    );
    request(&mut e, "ui_end", json!({"streamId":new["streamId"]}));
    assert_eq!(e.state, State::Done);
    assert_eq!(e.stream.forest.visible_count(), 5);
    assert_eq!(e.stream.trace.errors, 0);
}

#[test]
fn a_prompt_is_interruptible_before_the_first_byte_and_keeps_the_page_by_default() {
    let mut e = session();
    let original = request(
        &mut e,
        "ui_present",
        json!({"ndjson":format!("{TIME}{CARD}")}),
    );
    e.stream.model.set("/subject", json!("独立的周末草稿"));
    e.request_prompt("添加本周小结").unwrap();
    let waiting = e.snapshot(false);
    assert_eq!(waiting["state"], "waiting");
    assert_eq!(waiting["waitingFor"], "prompt");
    assert!(e.can_stop());
    rejected(&mut e, "ui_present", json!({"ndjson":CARD}));
    rejected(
        &mut e,
        "ui_begin",
        json!({"mode":"replace","ifEpoch":original["epoch"]}),
    );
    rejected(&mut e, "ui_cancel", json!({"promptSeq":2}));
    rejected(&mut e, "ui_cancel", json!({"promptSeq":1,"requestId":1}));
    let stop = request(&mut e, "ui_cancel", json!({"promptSeq":1}));
    assert!(stop["waitingFor"].is_null() && !e.can_stop());
    assert_eq!(e.events_after(1)["events"][0]["promptSeq"], 1);
    rejected(&mut e, "ui_present", json!({"promptSeq":1,"ndjson":CARD}));
    e.request_prompt("按月统计").unwrap();
    let prompt = e.pending_prompt().unwrap();
    let view = r#"{"id":"duration","type":"metric","props":{"sourceId":"write","aggregate":"sum","column":"时长","label":"分钟"}}"#;
    let updated = request(
        &mut e,
        "ui_present",
        json!({"promptSeq":prompt,"ifEpoch":stop["epoch"],"ndjson":view}),
    );
    assert_eq!(updated["revision"], original["revision"]);
    assert_eq!(updated["nodeCount"], 6);
    assert_eq!(e.stream.model.get("/subject"), "独立的周末草稿");
    assert!(
        e.events_after(prompt)["events"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    e.request_prompt("重新开始").unwrap();
    let seq = e.pending_prompt().unwrap();
    let new_page = request(
        &mut e,
        "ui_present",
        json!({"promptSeq":seq,"mode":"replace","ndjson":CARD}),
    );
    assert_ne!(new_page["revision"], original["revision"]);
    assert!(e.stream.model.0.is_empty());
    assert!(e.events_after(seq)["events"].as_array().unwrap().is_empty());
    e.request_prompt("会被 Esc 取消").unwrap();
    e.interrupt();
    assert!(e.pending_prompt().is_none());
    assert_eq!(e.state, State::Stopped);
    let epoch = e.epoch;
    e.clear_local();
    rejected(&mut e, "ui_present", json!({"ifEpoch":epoch,"ndjson":CARD}));
}

#[test]
fn a_broken_report_can_be_repaired_in_place_without_sending_drafts() {
    let mut e = session();
    let start = request(&mut e, "ui_begin", json!({}));
    let draft = r#"{"id":"plan","type":"field","props":{"label":"内容","bind":"/plan"}}
{"id":"monthly","type":"metric","props":{"label":"本月","scope":"thisMonth","dateColumn":"日期","sourceId":"save","aggregate":"count"}}
{"id":"save","type":"button","props":{"label":"写入","actionId":"save_local_form","context":{"日期":"@path:/plan","分钟":"@path:/time"}}}
{"id":"done","type":"progress","props":{"aggregate":"completion","context":{"阅读":"@path:/plan"}}}
{"id":"trend","type":"chart","props":{"x":"日期","y":"分钟","sourceId":"deleted"}}
{"id":"total","type":"metric","props":{"label":"累计","sourceId":"save","column":"笔误","aggregate":"sum"}}
{"id":"submit","type":"button","props":{"label":"发送","actionId":"send","context":{"数据":"@path:/removed"}}}
"#;
    request(
        &mut e,
        "ui_push",
        json!({"streamId":start["streamId"],"chunk":draft}),
    );
    assert!(e.snapshot(true).get("issues").is_none());
    e.stream.model.set("/plan", json!("个人笔记不可读"));
    e.stream.model.set("/removed", json!("已失效的数据"));
    request(&mut e, "ui_end", json!({"streamId":start["streamId"]}));
    let view = e.snapshot(true);
    assert_eq!(view["errors"], 0);
    assert!(!view.to_string().contains("个人笔记不可读"));
    assert!(!view.to_string().contains("已失效的数据"));
    assert!(e.action("submit").is_err());
    assert!(e.action("save").is_err());
    assert!(e.events.is_empty());
    let codes: Vec<_> = view["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["code"].as_str().unwrap())
        .collect();
    assert_eq!(
        codes,
        [
            "expected_date",
            "missing_field",
            "expected_toggle",
            "missing_source",
            "invalid_projection",
            "missing_field"
        ]
    );
    let repair = r#"{"id":"day","type":"field","props":{"label":"日期","bind":"/date","inputType":"date","autoFill":"today"}}
{"id":"time","type":"field","props":{"label":"分钟","bind":"/time","inputType":"number"}}
{"id":"check","type":"toggle","props":{"label":"阅读","bind":"/check"}}
{"id":"save","type":"button","props":{"label":"写入","actionId":"save_local_form","context":{"日期":"@path:/date","分钟":"@path:/time"}}}
{"id":"done","type":"progress","props":{"aggregate":"completion","context":{"阅读":"@path:/check"}}}
{"id":"trend","type":"chart","props":{"x":"日期","y":"分钟","sourceId":"save"}}
{"id":"total","type":"metric","props":{"label":"累计","sourceId":"save","column":"分钟","aggregate":"sum"}}
{"id":"submit","type":"button","props":{"label":"发送","actionId":"send","context":{"数据":"@path:/time"}}}"#;
    request(
        &mut e,
        "ui_present",
        json!({"mode":"append","ndjson":repair}),
    );
    assert_eq!(e.snapshot(true)["issues"], json!([]));
    assert_eq!(e.stream.model.get("/plan"), "个人笔记不可读");
    assert_eq!(e.revision, view["revision"]);
}

#[test]
fn repeated_editor_changes_keep_one_draft_and_validate_before_replacing() {
    let mut e = session();
    e.insert(&format!("{TIME}{CARD}"), Origin::Agent).unwrap();
    let edit = |e: &mut Engine, id: &str, kind: &str, options: Value| {
        let mut node = json!({"id":id,"type":"field","parentId":"log",
            "props":{"label":"科目","bind":"@command:subject","inputType":kind}});
        if !options.is_null() {
            node["props"]["options"] = options;
        }
        e.insert(&node.to_string(), Origin::Agent).unwrap();
    };
    edit(&mut e, "subject", "select", json!(["数学", "语文"]));
    assert_eq!(e.stream.model.get("/subject"), "数学");
    edit(&mut e, "subject", "select", json!(["物理", "化学"]));
    assert_eq!(e.stream.model.get("/subject"), "数学");
    edit(&mut e, "subject", "textarea", Value::Null);
    e.stream.model.set("/subject", json!("自选课"));
    edit(&mut e, "subject_picker", "select", json!(["语文", "英语"]));
    assert_eq!(e.stream.trace.errors, 0);
    assert_eq!(e.stream.model.get("/subject"), "自选课");
    e.stream.model.set("/minutes", json!(30));
    e.action("write").unwrap();
    let request = e.confirmation.as_ref().unwrap();
    assert_eq!(request.payload["内容"], "自选课");
    assert_eq!(
        request
            .reset_after_save(&e.stream.forest, &e.stream.model)
            .get("/subject"),
        "语文"
    );
    e.dismiss();
    let before = e.stream.forest.snapshot();
    assert!(!before.contains("自选课"));
    assert!(!e.stream.trace.text().contains("自选课"));
    edit(&mut e, "subject_picker", "select", json!([]));
    edit(&mut e, "subject", "number", Value::Null);
    assert_eq!(e.stream.trace.errors, 2);
    assert_eq!(e.stream.forest.snapshot(), before);
    assert_eq!(e.stream.model.get("/subject"), "自选课");
    e.delete_node("subject_picker").unwrap();
    edit(&mut e, "subject", "number", Value::Null);
    assert_eq!(e.stream.trace.errors, 3);
    assert_eq!(
        e.stream.forest.nodes["subject"].text("inputType"),
        "textarea"
    );
    assert!(
        !e.stream
            .trace
            .lines
            .back()
            .unwrap()
            .caption
            .contains("自选课")
    );
    e.stream.model.set("/subject", json!("99"));
    edit(&mut e, "subject", "number", Value::Null);
    assert_eq!(e.stream.forest.nodes["subject"].text("inputType"), "number");
    assert_eq!(e.stream.model.get("/subject"), "99");
    edit(&mut e, "subject", "text", Value::Null);
    e.stream.model.set("/subject", json!("2026-12-23"));
    edit(&mut e, "subject", "date", Value::Null);
    assert_eq!(e.stream.trace.errors, 3);
    assert_eq!(e.stream.forest.nodes["subject"].text("inputType"), "date");
    assert_eq!(e.stream.model.get("/subject"), "2026-12-23");
}

#[test]
fn invalid_component_semantics_do_not_replace_the_original_typed_draft() {
    let mut e = session();
    e.insert(&format!("{TIME}{CARD}"), Origin::Agent).unwrap();
    e.stream.model.set("/minutes", json!(25));
    e.insert(
        r#"{"id":"minutes","type":"toggle","props":{"label":"切换","bind":"/minutes"}}"#,
        Origin::Agent,
    )
    .unwrap();
    assert_eq!(e.stream.trace.errors, 1);
    assert_eq!(e.stream.forest.nodes["minutes"].text("inputType"), "number");
    assert_eq!(e.stream.model.get("/minutes"), 25);
    for invalid in [
        json!({"type":"field","props":{"label":"时间","bind":"/x","inputType":"date","autoFill":"now"}}),
        json!({"type":"field","props":{"label":"时间","bind":"/x","inputType":"number","min":5,"max":2}}),
        json!({"type":"text","props":{"text":"说明","bind":"/x"}}),
        json!({"type":"metric","props":{"label":"时间","value":"5","actionId":"send"}}),
        json!({"type":"button","props":{"label":"保存","actionId":"save_local_form","context":{"a":"@path:/a","b":"@path:/a"}}}),
        json!({"type":"button","props":{"label":"保存","actionId":"save_local_form","context":{"a":"@path:/a"},"clearAfterSave":["b"]}}),
    ] {
        let mut invalid = invalid;
        invalid["id"] = json!("bad");
        assert!(Node::parse(&invalid.to_string()).is_err(), "{invalid}");
    }
}

#[test]
fn a_saved_exam_table_can_show_every_field_including_column_thirteen() {
    use convo::{analysis::Records, stream::Stream};
    let mut stream = Stream::default();
    let mut context = serde_json::Map::new();
    let columns = [
        "学校",
        "年级",
        "班级",
        "姓名",
        "学号",
        "学期",
        "考试日期",
        "考试名称",
        "科目",
        "满分",
        "得分",
        "排名",
        "备注",
    ];
    for (i, name) in columns.iter().enumerate() {
        let path = format!("/field{i}");
        let mut props = json!({"label":name, "bind":path});
        if i == 7 || i == 8 {
            props["inputType"] = json!("select");
            props["options"] = if i == 7 {
                json!(["月考", "期末"])
            } else {
                json!(["语文", "数学"])
            };
        }
        stream.append(
            &json!({"id":format!("f{i}"),"type":"field","props":props}).to_string(),
            Origin::Agent,
        );
        context.insert(name.to_string(), json!(format!("@path:{path}")));
    }
    stream.append(&json!({"id":"save","type":"button","props":{"actionId":"save_local_form","label":"保存","context":context}}).to_string(), Origin::Agent);
    for rows in [None, Some(json!([]))] {
        let mut props = json!({"sourceId":"save","columns":columns});
        if let Some(rows) = rows {
            props["rows"] = rows;
        }
        stream.append(
            &json!({"id":"records_table","type":"table","props":props}).to_string(),
            Origin::Agent,
        );
        assert_eq!(stream.trace.errors, 0);
        assert!(stream.forest.issues().is_empty());
        let mut records = Records::default();
        let mut record = stream.model.clone();
        record.set("/field0", json!("学校 A"));
        record.set("/field12", json!("进步了"));
        records.0.insert("save".to_owned(), vec![record]);
        let mut view = stream.forest.nodes["records_table"].clone();
        records
            .populate(&mut view, &stream.forest, &stream.model)
            .unwrap();
        let row = &view.array("rows")[0];
        assert_eq!(row[0], "学校 A");
        assert_eq!(row.as_array().unwrap().len(), 13);
        assert_eq!(row[12], "进步了");
        assert!(!stream.forest.snapshot().contains("进步了"));
    }
}

#[test]
fn table_validation_identifies_the_row_and_does_not_allow_fake_saved_data() {
    let table = |props| {
        Node::parse(&json!({"id":"records_table","type":"table","props":props}).to_string())
    };
    assert!(table(json!({"columns":vec!["col";100],"rows":[vec![0;100]]})).is_ok());
    assert!(
        table(json!({"columns":vec!["col";101],"rows":[]}))
            .unwrap_err()
            .contains("101 列")
    );
    for props in [
        json!({"columns":[],"rows":[]}),
        json!({"columns":[4],"rows":[]}),
        json!({"columns":["科目"],"rows":[[{}]]}),
        json!({"columns":["科目"],"rows":vec![vec!["数学"];201]}),
        json!({"columns":["科目"],"sourceId":"save","rows":null}),
        json!({"columns":["科目"],"sourceId":"save","rows":[["数学"]]}),
    ] {
        assert!(table(props).is_err());
    }
    let error =
        table(json!({"columns":["考试","科目"],"rows":[["月考","数学"],["期末"]]})).unwrap_err();
    for part in ["records_table", "第 2 行", "1 个单元格", "2 列"] {
        assert!(error.contains(part), "{error}");
    }
}

#[test]
fn correcting_a_rejected_view_removes_its_error_card_but_preserves_the_trace() {
    let mut engine = Engine::default();
    let id = engine
        .begin_external(Owner::Model, "model", true, None)
        .unwrap();
    engine
        .external_chunk(
            id,
            r#"{"id":"table","type":"table","props":{"columns":["得分"],"rows":[[]]}}
{"id":"score","type":"field","props":{"label":"得分","bind":"/score"}}
{"id":"records","type":"table","props":{"columns":["得分"],"sourceId":"save"}}"#
                .as_bytes(),
        )
        .unwrap();
    engine.end_external(id, true, "").unwrap();
    assert_eq!(engine.state, State::Done);
    assert_eq!(engine.turn_errors(), 2);
    assert!(
        engine
            .response_error
            .as_ref()
            .unwrap()
            .contains("数据源 save")
    );
    let id = engine
        .begin_external(Owner::Model, "", false, None)
        .unwrap();
    engine.external_chunk(id, r#"{"id":"table","type":"table","props":{"columns":["得分"],"rows":[[100]]}}
{"id":"save","type":"button","props":{"label":"保存","actionId":"save_local_form","context":{"得分":"@path:/score"}}}"#.as_bytes()).unwrap();
    engine.end_external(id, true, "").unwrap();
    assert!(engine.stream.forest.issues().is_empty());
    assert!(engine.stream.forest.iter().all(|n| !n.id.starts_with('~')));
    assert_eq!(engine.stream.trace.errors, 1);
    assert_eq!(engine.turn_errors(), 0);
    assert!(engine.response_error.is_none());
}
