use super::*;
use serde_json::json;
use tempfile::tempdir;

fn read<T>(reply: Receiver<T>) -> T {
    reply.recv_blocking().expect("database operation failed")
}

#[test]
fn exam_form_revisions_keep_drafts_records_and_subject_averages_across_restart() {
    use crate::{
        analysis::Plan,
        runtime::{Engine, Owner, State},
        stream::Stream,
    };
    fn revise(e: &mut Engine, lines: &str) {
        let turn = e.begin_external(Owner::Model, "", false, None).unwrap();
        for bytes in lines.as_bytes().chunks(13) {
            e.external_chunk(turn, bytes).unwrap();
        }
        e.end_external(turn, true, "").unwrap();
        assert_eq!(e.state, State::Done);
        assert_eq!(
            e.stream.trace.errors,
            0,
            "{:?}",
            e.stream.trace.lines.back()
        );
        assert!(e.stream.forest.issues().is_empty());
    }
    fn submit(store: &Store, e: &mut Engine, score: u32) {
        e.stream.model.set("/score", json!(score));
        let mut page = panel("exams", "成绩");
        page.ndjson = e.stream.forest.snapshot();
        page.fields = e.stream.model.clone();
        assert!(!page.ndjson.contains("校内联考"));
        read(store.save(page, None));
        e.action("save").unwrap();
        e.confirm();
        let request = e.busy.as_ref().unwrap();
        let fields = request.local_form_fields(&e.stream.forest.nodes["save"]);
        let reset = request.reset_after_save(&e.stream.forest, &e.stream.model);
        assert_eq!(reset.0.len(), 2);
        assert_eq!(reset.get("/score"), "");
        assert_eq!(reset.get("/note"), "");
        assert!(read(store.commit_form(
            "exams".into(),
            request.node_id.clone(),
            "记录成绩".into(),
            fields,
            None,
            reset.0.keys().cloned().collect()
        )));
        e.stream.model.0.extend(reset.0);
        assert!(e.finish_local_form(request.request_id, true));
    }
    let dir = tempdir().unwrap();
    let path = dir.path().join("exams.sqlite3");
    let store = Store::at(Some(path.clone())).unwrap();
    let mut e = Engine::default();
    e.clear_for_model("model");
    revise(
        &mut e,
        r#"{"id":"exam","type":"card","props":{"title":"考试成绩记录"}}
{"id":"date","parentId":"exam","type":"field","props":{"label":"日期","bind":"/date","inputType":"date","value":"2026-12-16"}}
{"id":"exam_name","parentId":"exam","type":"field","props":{"label":"考试名称","bind":"/exam_name"}}
{"id":"subject","parentId":"exam","type":"field","props":{"label":"科目","bind":"/subject","inputType":"input"}}
{"id":"max","parentId":"exam","type":"field","props":{"label":"满分","bind":"/max","inputType":"number","value":100}}
{"id":"score","parentId":"exam","type":"field","props":{"label":"得分","bind":"/score","inputType":"number","min":0}}
{"id":"note","parentId":"exam","type":"field","props":{"label":"备注","bind":"/note","inputType":"textarea"}}
{"id":"save","parentId":"exam","type":"button","props":{"label":"记录成绩","actionId":"save_local_form","context":{"日期":"@path:/date","考试名称":"@path:/exam_name","科目":"@path:/subject","满分":"@path:/max","得分":"@path:/score","备注":"@path:/note"},"required":["考试名称","科目","得分"],"clearAfterSave":["得分","备注"]}}"#,
    );
    e.stream.model.set("/exam_name", json!("校内联考"));
    e.stream.model.set("/subject", json!("数学"));
    e.stream.model.set("/note", json!("第一次"));
    submit(&store, &mut e, 80);
    revise(
        &mut e,
        r#"{"id":"stats","parentId":"exam","type":"chart","props":{"x":"科目","y":"得分","aggregate":"average","bucket":"category","scope":"all","sourceId":"save","chartStyle":"bar"}}"#,
    );
    let order = e.stream.forest.children("exam").to_vec();
    e.stream.model.set("/subject", json!(""));
    e.stream.model.set("/score", json!(90));
    revise(
        &mut e,
        r#"{"id":"exam_name","parentId":"exam","type":"field","props":{"label":"考试名称","bind":"/exam_name","inputType":"select","options":["月考","期中","期末"]}}
{"id":"subject","parentId":"exam","type":"field","props":{"label":"科目","bind":"/subject","inputType":"select","options":["语文","数学","英语"],"value":"数学"}}"#,
    );
    assert_eq!(e.stream.forest.children("exam"), order);
    assert_eq!(e.stream.model.get("/exam_name"), "校内联考");
    assert_eq!(e.stream.model.get("/subject"), "数学");
    assert_eq!(e.stream.model.get("/score"), 90);
    submit(&store, &mut e, 90);
    e.stream.model.set("/subject", json!("英语"));
    e.stream.model.set("/exam_name", json!("月考"));
    submit(&store, &mut e, 98);
    drop(store);

    let store = Store::at(Some(path)).unwrap();
    let saved = read(store.load("exams".into()));
    let stream = Stream::from_snapshot(&saved.ndjson, saved.fields).unwrap();
    assert_eq!(stream.forest.children("exam"), order);
    assert_eq!(stream.forest.nodes["subject"].text("inputType"), "select");
    assert_eq!(stream.model.get("/exam_name"), "月考");
    assert_eq!(stream.model.get("/subject"), "英语");
    assert_eq!(stream.model.get("/date"), "2026-12-16");
    assert_eq!(stream.model.get("/max"), 100);
    assert_eq!(stream.model.get("/score"), "");
    let records = read(store.form_rows("exams".into(), Plan::for_month(&stream.forest, "2026-12")));
    let mut chart = stream.forest.nodes["stats"].clone();
    records
        .populate(&mut chart, &stream.forest, &stream.model)
        .unwrap();
    assert_eq!(
        chart.props["data"],
        json!([{"label":"英语","value":98.0},{"label":"数学","value":85.0}])
    );
    // Refill the first, pre-revision record into the current selectors.
    e.stream = stream;
    let first = read(store.records("exams".into(), 0, 10))
        .items
        .pop()
        .unwrap();
    let record = read(store.record("exams".into(), first.id));
    e.stream.model.0.extend(record.fields.0);
    e.action("save").unwrap();
    let payload = &e.confirmation.as_ref().unwrap().payload;
    assert_eq!(payload["考试名称"], "校内联考");
    assert_eq!(payload["得分"], 80);
}

fn panel(id: &str, city: &str) -> Panel {
    let mut fields = Model::default();
    fields.set("/name", json!(city));
    fields.set("/count", json!(3));
    fields.set("/items", json!([{"done":true}]));
    Panel {
        id: id.into(), title: format!("{city}天气"), preview: "逐日统计".into(),
        ndjson: r#"{"id":"city","parentId":null,"type":"field","props":{"bind":"/name","label":"城市"}}"#.into(),
        fields, layout: CanvasLayout::default(), scene: None, source: "weather".into(),
    }
}

#[test]
fn recent_edits_survive_immediate_shutdown_and_are_isolated_by_panel() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("convo.db");
    {
        let store = Store::at(Some(file.clone())).unwrap();
        store.save(panel("first", "上海"), None);
        store.save(panel("second", "杭州"), None);
        for index in 1..=300 {
            store.edit("first", "/count", json!(index));
        }
        store.edit("first", "/name", json!("圣何塞"));
        store.edit("first", "/active", json!(false));
    }
    let store = Store::at(Some(file)).unwrap();
    let first = read(store.load("first".into()));
    let second = read(store.load("second".into()));
    assert_eq!(first.fields.get("/name"), "圣何塞");
    assert_eq!(first.fields.get("/active"), false);
    assert_eq!(first.fields.get("/count"), 300);
    assert_eq!(first.fields.get("/items")[0]["done"], true);
    assert_eq!(second.fields.get("/name"), "杭州");
    assert_eq!(second.fields.get("/count"), 3);
    assert!(store.warnings.is_empty());
}

#[test]
fn reads_flush_edits_and_record_queries_are_scoped_and_paginated() {
    let dir = tempdir().unwrap();
    let store = Store::at(Some(dir.path().join("test.db"))).unwrap();
    read(store.save(panel("a", "上海"), Some(("提交".into(), Value::Null))));
    read(store.save(panel("b", "杭州"), None));
    store.edit("a", "/name", json!("南京"));
    let mut changed = read(store.load("a".into()));
    assert_eq!(changed.fields.get("/name"), "南京");
    changed.fields.set("/computed/amount", json!(42.5));
    changed.fields.0.remove("/count");
    read(store.save(
        changed.clone(),
        Some(("结果".into(), json!({"amount":{"value":42.5}}))),
    ));
    assert_eq!(read(store.load("a".into())).fields, changed.fields);
    read(store.save_record("a".into(), "手动保存".into(), changed.fields));
    let page = read(store.records("a".into(), 0, 2));
    assert!(page.more);
    assert_eq!(page.items[0].label, "手动保存");
    assert_eq!(
        read(store.record("a".into(), page.items[1].id))
            .fields
            .get("/computed/amount"),
        42.5
    );
    assert_eq!(
        read(store.record("a".into(), page.items[1].id)).results["amount"]["value"],
        42.5
    );
    let older = read(store.records("a".into(), 2, 2));
    assert!(!older.more);
    let first_id = older.items[0].id;
    assert_eq!(
        read(store.record("a".into(), first_id)).fields.get("/name"),
        "上海"
    );
    assert!(store.record("b".into(), first_id).recv_blocking().is_err());
    read(store.delete("a".into()));
    assert!(read(store.records("a".into(), 0, 5)).items.is_empty());
    assert_eq!(read(store.load("b".into())).fields.get("/name"), "杭州");
}

#[test]
fn every_panel_can_be_found_beyond_the_first_thirty_two() {
    let dir = tempdir().unwrap();
    let store = Store::at(Some(dir.path().join("test.db"))).unwrap();
    for index in 0..51 {
        store.save(panel(&index.to_string(), "测试"), None);
    }
    let mut ids = Vec::new();
    loop {
        let page = read(store.list(ids.len(), 7));
        ids.extend(page.items.into_iter().map(|item| item.id));
        if !page.more {
            break;
        }
    }
    assert_eq!(
        ids,
        (0..51).rev().map(|n| n.to_string()).collect::<Vec<_>>()
    );
    assert_eq!(read(store.load(ids[50].clone())).title, "测试天气");
}

#[test]
fn rollback_leaves_the_previous_panel_values_and_records_intact() {
    let dir = tempdir().unwrap();
    let store = Store::at(Some(dir.path().join("test.db"))).unwrap();
    read(store.save(panel("a", "上海"), None));
    read(store.run(|db| {
        db.execute_batch(
            "CREATE TRIGGER reject_field BEFORE INSERT ON panel_data
         WHEN NEW.key='/count' BEGIN SELECT RAISE(ABORT, 'reject'); END;",
        )
    }));
    assert!(
        store
            .save(panel("a", "其他"), Some(("不应保存".into(), Value::Null)))
            .recv_blocking()
            .is_err()
    );
    assert!(read(store.warnings.clone()).contains("失败"));
    let old = read(store.load("a".into()));
    assert_eq!(old.title, "上海天气");
    assert_eq!(old.fields, panel("a", "上海").fields);
    assert!(read(store.records("a".into(), 0, 1)).items.is_empty());
}

fn expenses() -> crate::stream::Forest {
    use crate::stream::{Origin, Stream};
    // A saved layout can precede its source in a streamed response.
    let nodes = r#"{"id":"total","type":"metric","props":{"label":"累计","aggregate":"sum","column":"金额","sourceId":"bill","scope":"all","precision":2}}
{"id":"count","type":"metric","props":{"label":"总笔数","aggregate":"count","sourceId":"bill","scope":"all"}}
{"id":"current","type":"metric","props":{"label":"本月","aggregate":"sum","column":"金额","sourceId":"bill","scope":"thisMonth","dateColumn":"日期"}}
{"id":"recent","type":"metric","props":{"label":"近期","aggregate":"sum","column":"金额","sourceId":"bill"}}
{"id":"months","type":"chart","props":{"x":"日期","y":"金额","aggregate":"sum","bucket":"month","limit":2,"sourceId":"bill","scope":"all"}}
{"id":"days","type":"chart","props":{"x":"日期","y":"金额","aggregate":"average","bucket":"day","limit":2,"sourceId":"bill","scope":"thisMonth","dateColumn":"日期"}}
{"id":"rank","type":"chart","props":{"x":"分类","y":"金额","aggregate":"sum","bucket":"category","chartStyle":"bar","limit":2,"sourceId":"bill","scope":"thisMonth","dateColumn":"日期"}}
{"id":"date","type":"field","props":{"bind":"/date","label":"日期","inputType":"date"}}
{"id":"amount","type":"field","props":{"bind":"/amount","label":"金额","inputType":"number"}}
{"id":"category","type":"field","props":{"bind":"/category","label":"分类"}}
{"id":"note","type":"field","props":{"bind":"/note","label":"摘要"}}
{"id":"bill","type":"button","props":{"label":"记一笔","actionId":"save_local_form","context":{"日期":"@path:/date","金额":"@path:/amount","分类":"@path:/category","摘要":"@path:/note"}}}
{"id":"other","type":"button","props":{"label":"充值","actionId":"save_local_form","context":{"金额":"@path:/amount"}}}
{"id":"balance","type":"metric","props":{"label":"充值","aggregate":"sum","column":"金额","sourceId":"other"}}"#;
    let mut stream = Stream::default();
    stream.push(nodes.as_bytes(), Origin::Editor);
    stream.finish(Origin::Editor);
    assert_eq!(stream.trace.errors, 0);
    assert!(stream.forest.issues().is_empty());
    stream.forest
}

fn purchase(date: &str, amount: f64, note: &str) -> Model {
    let mut fields = Model::default();
    fields.set("/date", json!(date));
    fields.set("/amount", json!(format!("{amount:.2}")));
    fields.set("/category", json!("日常"));
    fields.set("/note", json!(note));
    fields
}

fn report(store: &Store, month: &str) -> Value {
    let forest = expenses();
    let records = read(store.form_rows(
        "home".into(),
        crate::analysis::Plan::for_month(&forest, month),
    ));
    assert!(records.0["bill"].len() <= crate::analysis::MAX_ROWS);
    let mut result = json!({});
    for id in [
        "total", "count", "current", "recent", "months", "days", "balance", "rank",
    ] {
        let mut node = forest.nodes[id].clone();
        if records
            .populate(&mut node, &forest, &Model::default())
            .is_ok()
        {
            result[id] = node
                .props
                .remove(if matches!(id, "months" | "days" | "rank") {
                    "data"
                } else {
                    "value"
                })
                .unwrap();
        }
    }
    assert!(!forest.snapshot().contains("超市"));
    result
}

#[test]
fn personal_ledger_reopens_with_bounded_details_but_complete_calendar_statistics() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("家用账本.sqlite3");
    {
        let store = Store::at(Some(file.clone())).unwrap();
        read(store.save(panel("home", "家庭"), None));
        read(store.save(panel("work", "工作"), None));
        let other = purchase("2026-12-10", 999.0, "其他");
        read(store.save_record("home".into(), "手动保存".into(), other.clone()));
        read(store.save_form("work".into(), "bill".into(), "记一笔".into(), other.clone()));
        read(store.save_form("home".into(), "other".into(), "充值".into(), other));
        for _ in 0..130 {
            store.save_form(
                "home".into(),
                "bill".into(),
                "记一笔".into(),
                purchase("2026-11-30", 1.0, "公交"),
            );
        }
        for (date, amount) in [
            ("2026-12-21", 7.5),
            ("2026-12-01", 10.0),
            ("2026-12-21 19:30", 2.5),
            ("2026-12-09", 6.0),
            ("2025-12-31", 8.0),
            ("2026-11-30", 4.0),
        ] {
            read(store.save_form(
                "home".into(),
                "bill".into(),
                "记一笔".into(),
                purchase(date, amount, "超市"),
            ));
        }
    }
    let store = Store::at(Some(file)).unwrap();
    let december = report(&store, "2026-12");
    assert_eq!(december["total"], "168.00");
    assert_eq!(december["count"], "136");
    assert_eq!(december["balance"], "999");
    assert_eq!(december["current"], "26");
    assert_eq!(december["recent"], "152");
    assert_eq!(
        december["months"],
        json!([{"label":"2026-11","value":134.0},{"label":"2026-12","value":26.0}])
    );
    assert_eq!(
        december["days"],
        json!([{"label":"2026-12-09","value":6.0},{"label":"2026-12-21","value":5.0}])
    );
    assert_eq!(report(&store, "2026-11")["current"], "134");
    let january = report(&store, "2027-01");
    assert_eq!(january["current"], "—");
    assert!(january.get("days").is_none());
    assert!(store.warnings.is_empty());
}

#[test]
fn category_totals_sort_after_grouping_and_invalid_measurements_cannot_evict_a_period() {
    let dir = tempdir().unwrap();
    let store = Store::at(Some(dir.path().join("records.sqlite3"))).unwrap();
    read(store.save(panel("home", "家庭"), None));
    let add = |date: &str, category: &str, value: Value| {
        let mut row = purchase(date, 0., "");
        row.set("/category", json!(category));
        row.set("/amount", value);
        read(store.save_form("home".into(), "bill".into(), "记一笔".into(), row));
    };
    add("2026-11-30", "A", json!(999));
    add("2026-12-01", "B", json!(32));
    add("2026-12-02", "C", json!(25));
    add("2026-12-02", " A ", json!(32));
    add("2026-12-01", "C", json!(9));
    add("2026-12-31", "D", json!("--"));
    add("2026-12-30", "E", Value::Null);
    let december = report(&store, "2026-12");
    assert_eq!(
        december["rank"],
        json!([{"label":"C","value":34.0},{"label":"A","value":32.0}])
    );
    assert_eq!(
        december["days"],
        json!([{"label":"2026-12-01","value":20.5},{"label":"2026-12-02","value":28.5}])
    );
    let forest = expenses();
    let user_error = || {
        let records = read(store.form_rows(
            "home".into(),
            crate::analysis::Plan::for_month(&forest, "2027-01"),
        ));
        let mut view = forest.nodes["rank"].clone();
        records
            .populate(&mut view, &forest, &Model::default())
            .unwrap_err()
    };
    for i in 0..=crate::analysis::MAX_ROWS {
        add("2027-01-01", &format!("项目{i}"), json!(2));
    }
    assert!(user_error().contains("120"));
    assert_eq!(report(&store, "2026-12")["rank"], december["rank"]);
    add("2027-01-02", &"类".repeat(81), json!(1));
    assert!(user_error().contains("80"));
}

#[test]
fn export_form_csv_keeps_only_confirmed_columns_from_one_source_and_never_overwrites() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("个人.sqlite3");
    let store = Store::at(Some(db.clone())).unwrap();
    let registry = crate::templates::Registry::default();
    let id = read(store.open_tool(registry.by_name("ledger").unwrap()));
    let out = dir.path().join("本机 记录.csv");
    let export = || read(store.export_csv(id.clone(), "tool.save".into(), out.clone()));
    assert!(export().is_err());
    assert!(!out.exists());
    let mut values = Model::default();
    values.set("/tool/date", json!("2026-10-02"));
    values.set("/tool/amount", json!(18.75));
    values.set("/tool/category", json!("餐饮"));
    values.set("/tool/note", json!("早餐,\"茶\"\r\n点心"));
    values.set("/other", json!("其他表单"));
    read(store.save_form(
        id.clone(),
        "tool.save".into(),
        "记一笔".into(),
        values.clone(),
    ));
    values.set("/tool/note", json!("  =2+3"));
    read(store.save_form(
        id.clone(),
        "tool.save".into(),
        "记一笔".into(),
        values.clone(),
    ));
    values.set("/tool/note", json!("私有"));
    store.edit(&id, "/tool/note", json!("草稿"));
    read(store.save_form(
        id.clone(),
        "unrelated".into(),
        "其他".into(),
        values.clone(),
    ));
    read(store.save_record(id.clone(), "手动".into(), values));
    assert_eq!(export(), Ok(2));
    let csv = fs::read_to_string(&out).unwrap();
    assert_eq!(
        csv,
        concat!(
            "\u{feff}\"日期\",\"金额（元）\",\"分类\",\"备注\"\r\n",
            "\"2026-10-02\",\"18.75\",\"餐饮\",\"早餐,\"\"茶\"\"\r\n点心\"\r\n",
            "\"2026-10-02\",\"18.75\",\"餐饮\",\"'  =2+3\"\r\n",
        )
    );
    assert!(export().is_err());
    assert_eq!(fs::read_to_string(&out).unwrap(), csv);
    let other = dir.path().join("private.csv");
    assert!(read(store.export_csv(id.clone(), "unrelated".into(), other.clone())).is_err());
    assert!(!other.exists());
    assert!(
        read(store.export_csv(id.clone(), "tool.save".into(), dir.path().join("bad.txt"))).is_err()
    );
    assert_eq!(read(store.load(id)).fields.get("/tool/note"), "草稿");
    assert!(store.warnings.is_empty());
}

#[test]
fn malformed_record_does_not_publish_a_partial_csv_or_leave_a_temporary_copy() {
    let dir = tempdir().unwrap();
    let store = Store::at(None).unwrap();
    let registry = crate::templates::Registry::default();
    let id = read(store.open_tool(registry.by_name("ledger").unwrap()));
    read(store.save_form(
        id.clone(),
        "tool.save".into(),
        "有效".into(),
        Model::default(),
    ));
    read(store.save_form(
        id.clone(),
        "tool.save".into(),
        "损坏".into(),
        Model::default(),
    ));
    read(store.run(|db| {
        db.execute(
            "UPDATE panel_records SET fields_json='bad' WHERE label='损坏'",
            [],
        )
    }));
    let result = read(store.export_csv(id, "tool.save".into(), dir.path().join("出错.csv")));
    assert!(result.is_err());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn find_correct_and_remove_a_purchase_without_overwriting_a_second_window() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("records.sqlite3");
    let store = Store::at(Some(path.clone())).unwrap();
    read(store.save(panel("home", "家庭"), None));
    read(store.save(panel("work", "工作"), None));
    let old = purchase("2026-12-01", 100.0, "周末超市 20%_OFF");
    for fields in [
        old.clone(),
        purchase("2026-12-02", 8.0, "超市早餐"),
        purchase("2026-12-03", 3.0, "地铁"),
    ] {
        read(store.save_form("home".into(), "bill".into(), "记一笔".into(), fields));
    }
    let find =
        |word: &str, offset| read(store.search_records("home".into(), word.into(), offset, 1));
    let first = find("超市", 0);
    assert!(first.more);
    assert!(!first.items[0].preview.contains("超市"));
    let second = find("超市", 1);
    assert!(!second.more);
    let id = second.items[0].id;
    assert_eq!(find("%_off", 0).items[0].id, id);
    assert!(find("记一笔", 0).more);
    assert!(find("周_超市", 0).items.is_empty());
    let selected = read(store.record("home".into(), id));
    assert_eq!(selected.source.as_deref(), Some("bill"));
    let other = Store::at(Some(path)).unwrap();
    let edit = |panel: &str, source: &str, fields| {
        read(other.commit_form(
            panel.into(),
            source.into(),
            String::new(),
            fields,
            Some(selected.clone()),
            vec![],
        ))
    };
    let corrected = purchase("2026-11-30", 10.0, "已更正");
    assert!(!edit("work", "bill", corrected.clone()));
    assert!(!edit("home", "other", corrected.clone()));
    assert!(!edit("home", "bill", Model::default()));
    assert!(edit("home", "bill", corrected.clone()));
    assert!(!edit("home", "bill", old));
    assert!(!read(store.delete_record("home".into(), selected)));
    assert!(find("%_", 0).items.is_empty());
    assert_eq!(find("已更正", 0).items[0].id, id);
    assert_eq!(read(store.records("home".into(), 0, 10)).items.len(), 3);
    let updated = report(&store, "2026-12");
    assert_eq!(updated["total"], "21.00");
    assert_eq!(updated["current"], "11");
    let latest_id = find("地铁", 0).items[0].id;
    let latest = read(store.record("home".into(), latest_id));
    assert!(!read(other.delete_record("work".into(), latest.clone())));
    assert!(read(other.delete_record("home".into(), latest.clone())));
    assert_eq!(report(&store, "2026-12")["total"], "18.00");
    read(other.save_form(
        "home".into(),
        "bill".into(),
        "记一笔".into(),
        latest.fields.clone(),
    ));
    assert!(!read(store.delete_record("home".into(), latest)));
    assert_eq!(report(&store, "2026-12")["total"], "21.00");
    assert!(store.warnings.is_empty());
}
#[test]
fn export_a_running_ledger_without_overwrite_then_restore_to_an_independent_profile() {
    let dir = tempdir().unwrap();
    let live = dir.path().join("个人账本.sqlite3");
    let target = dir.path().join("十二月 备份.sqlite3");
    let cli = dir.path().join("副本.sqlite3");
    assert!(backup_file(&live, &target).is_err());
    assert!(!live.exists() && !target.exists());
    let store = Store::at(Some(live.clone())).unwrap();
    read(store.save(panel("home", "家庭"), None));
    read(store.save_form(
        "home".into(),
        "bill".into(),
        "记一笔".into(),
        purchase("2026-12-10", 13.0, "超市"),
    ));
    store.edit("home", "/name", json!("未提交的草稿"));
    read(store.backup(target.clone())).unwrap();
    let immutable = fs::read(&target).unwrap();
    assert!(read(store.backup(target.clone())).is_err());
    assert_eq!(immutable, fs::read(&target).unwrap());
    store.edit("home", "/name", json!("下一笔"));
    read(store.save_form(
        "home".into(),
        "bill".into(),
        "记一笔".into(),
        purchase("2026-12-11", 9.0, "午餐"),
    ));
    backup_file(&live, &cli).unwrap();
    let restored = Store::at(Some(target)).unwrap();
    assert_eq!(
        read(restored.load("home".into())).fields.get("/name"),
        "未提交的草稿"
    );
    assert_eq!(report(&restored, "2026-12")["total"], "13.00");
    let restored_cli = Store::at(Some(cli)).unwrap();
    assert_eq!(
        read(restored_cli.load("home".into())).fields.get("/name"),
        "下一笔"
    );
    assert_eq!(report(&restored_cli, "2026-12")["total"], "22.00");
    read(restored.delete("home".into()));
    assert_eq!(report(&store, "2026-12")["total"], "22.00");
}

#[test]
fn commit_and_reset_are_atomic_across_immediate_shutdown_and_later_typing() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("exercise.sqlite3");
    let store = Store::at(Some(file.clone())).unwrap();
    read(store.save(panel("h", "家庭"), None));
    let fields = purchase("2026-12-22", 12.0, "原备注");
    for (key, value) in &fields.0 {
        store.edit("h", key, value.clone());
    }
    store.edit("h", "/note", json!("下一笔"));
    let clear = vec!["/date".to_owned(), "/amount".into(), "/note".into()];
    read(store.run(|db| {
        db.execute_batch(
            "CREATE TRIGGER keep_draft BEFORE DELETE ON panel_data
        WHEN OLD.key='/amount' BEGIN SELECT RAISE(ABORT,'disk failure'); END;",
        )
    }));
    let submit = || {
        store.commit_form(
            "h".into(),
            "bill".into(),
            "保存".into(),
            fields.clone(),
            None,
            clear.clone(),
        )
    };
    assert!(submit().recv_blocking().is_err());
    assert!(read(store.records("h".into(), 0, 1)).items.is_empty());
    assert_eq!(
        read(store.load("h".into())).fields.get("/date"),
        "2026-12-22"
    );
    read(store.run(|db| db.execute_batch("DROP TRIGGER keep_draft")));
    let reply = submit();
    drop(store);
    assert!(read(reply));
    let store = Store::at(Some(file)).unwrap();
    let draft = read(store.load("h".into())).fields;
    assert!(!draft.0.contains_key("/date") && !draft.0.contains_key("/amount"));
    assert_eq!(draft.get("/category"), "日常");
    assert_eq!(draft.get("/note"), "下一笔");
    let id = read(store.records("h".into(), 0, 1)).items[0].id;
    assert_eq!(read(store.record("h".into(), id)).fields, fields);
}

#[test]
fn inaccessible_profile_signals_temporary_storage_and_can_be_rescued() {
    let dir = tempdir().unwrap();
    let blocked = dir.path().join("not-a-directory");
    fs::write(&blocked, "existing file").unwrap();
    let store = Store::at(Some(blocked.join("convo.sqlite3"))).unwrap();
    read(store.save(panel("local", "未落盘"), None));
    assert!(store.temporary() && read(store.warnings.clone()).contains("临时"));
    let copy = dir.path().join("rescue.sqlite3");
    read(store.backup(copy.clone())).unwrap();
    let restored = Store::at(Some(copy)).unwrap();
    assert_eq!(
        read(restored.load("local".into())).fields.get("/name"),
        "未落盘"
    );
    assert!(!restored.temporary());
}

#[test]
fn one_launcher_survives_concurrent_first_open_rename_restart_and_plugin_upgrade() {
    use crate::{stream::Stream, templates::Registry};
    let dir = tempdir().unwrap();
    let path = dir.path().join("home.sqlite3");
    let registry = Registry::default();
    let ledger = registry.by_name("记账").unwrap();
    let original_id;
    {
        let first = Store::at(Some(path.clone())).unwrap();
        let second = Store::at(Some(path.clone())).unwrap();
        let a = first.open_tool(ledger);
        let b = second.open_tool(ledger);
        original_id = read(a);
        let second_id = read(b);
        assert!(!first.temporary() && !second.temporary());
        assert_eq!(second_id, original_id);
        assert_eq!(read(first.list(0, 10)).items.len(), 1);
        let panel = read(first.load(original_id.clone()));
        let hydrated = Stream::from_snapshot(&panel.ndjson, panel.fields).unwrap();
        assert_eq!(
            hydrated.forest.nodes["tool"].text("templateSource"),
            "ledger"
        );
        assert_eq!(
            hydrated.forest.nodes["tool.trend"].text("sourceId"),
            "tool.save"
        );
        assert!(hydrated.model.get("/tool/date").is_string());
        first.edit(&original_id, "/tool/note", json!("明天再核对"));
        read(first.rename(original_id.clone(), "家庭 · 日常支出".into()));
        read(first.save_form(
            original_id.clone(),
            "tool.save".into(),
            "记一笔".into(),
            purchase("2026-11-01", 42.0, "早餐"),
        ));
        let journal_id = read(second.open_tool(registry.by_name("focus").unwrap()));
        assert_ne!(original_id, journal_id);
        assert!(read(second.records(journal_id, 0, 5)).items.is_empty());
    }
    let store = Store::at(Some(path)).unwrap();
    let mut replacement = registry.by_name("focus").unwrap().clone();
    replacement.id = ledger.id.clone();
    let id = read(store.open_tool(&replacement));
    assert_eq!(id, original_id);
    let old = read(store.load(id.clone()));
    assert_eq!(old.title, "家庭 · 日常支出");
    assert_eq!(old.fields.get("/tool/note"), "明天再核对");
    assert!(old.ndjson.contains("金额（元）"));
    assert_eq!(read(store.records(id.clone(), 0, 5)).items.len(), 1);
    read(store.delete(id.clone()));
    let fresh = read(store.open_tool(&replacement));
    assert_ne!(fresh, id);
    assert!(read(store.records(fresh.clone(), 0, 5)).items.is_empty());
    assert!(read(store.load(fresh)).ndjson.contains("专注日志"));
}

#[test]
fn old_database_is_upgraded_once_and_stays_readable() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("old.db");
    let db = Connection::open(&file).unwrap();
    db.execute_batch(
        "CREATE TABLE panels (id TEXT PRIMARY KEY,title TEXT,preview TEXT,ndjson TEXT,created_at INTEGER,updated_at INTEGER);
         INSERT INTO panels VALUES ('old','已有面板','摘要','{}',1700000000,1700000000);
         CREATE TABLE panel_records (id INTEGER PRIMARY KEY, panel_id TEXT, label TEXT, preview TEXT, fields_json TEXT, created_at INTEGER);
         INSERT INTO panel_records VALUES (1,'old','历史','已有记录','{}',1700000000000);"
    ).unwrap();
    drop(db);
    for _ in 0..2 {
        let store = Store::at(Some(file.clone())).unwrap();
        assert_eq!(read(store.load("old".into())).source, "local");
        assert_eq!(read(store.list(0, 1)).items[0].title, "已有面板");
        assert_eq!(
            read(store.records("old".into(), 0, 1)).items[0].label,
            "历史"
        );
        assert!(read(store.record("old".into(), 1)).results.is_null());
    }
    assert_eq!(
        Connection::open(file)
            .unwrap()
            .query_row("SELECT updated_at FROM panels", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        1700000000000
    );
}

#[test]
fn an_unwritable_location_falls_back_to_a_session_with_a_warning() {
    let dir = tempdir().unwrap();
    let store = Store::at(Some(dir.path().to_owned())).unwrap();
    assert!(read(store.warnings.clone()).contains("退出前"));
    store.save(panel("x", "南京"), None);
    assert_eq!(read(store.load("x".into())).title, "南京天气");
}

#[test]
fn custom_groups_saved_layout_and_live_shortcuts_survive_reopen() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("workspace.db");
    let mut a = panel("a", "成都");
    a.layout.hidden.insert("a1".into());
    a.layout.floating.push(Position {
        id: "city".into(),
        x: 58.5,
        y: 129.0,
    });
    {
        let store = Store::at(Some(path.clone())).unwrap();
        read(store.save(a.clone(), None));
        read(store.save(panel("b", "南昌"), None));
        read(store.save(panel("c", "南宁"), None));
        for id in ["a", "b", "a"] {
            read(store.pin_workbench(id.into(), true));
        }
        assert_eq!(read(store.workbench()).len(), 2);
        assert_eq!(read(store.workbench())[0].id, "a");
        for id in ["a", "c"] {
            read(store.set_group(id.into(), "  个人的 ' 研究  ".into()));
        }
        read(store.move_shortcut("b".into(), true));
        read(store.move_shortcut("b".into(), true));
        a.title = "成都·更新版".into();
        read(store.save(a.clone(), None));
        read(store.set_preference("background", "Mist".into()));
        assert!(store.warnings.is_empty());
    }
    let store = Store::at(Some(path)).unwrap();
    assert_eq!(
        read(store.preference("background")).as_deref(),
        Some("Mist")
    );
    let group = Some("个人的 ' 研究".to_string());
    let page = read(store.list_group(0, 1, group.clone()));
    assert!(page.more);
    let last = read(store.list_group(1, 1, group));
    assert!(!last.more);
    assert_ne!(page.items[0].id, last.items[0].id);
    assert_eq!(read(store.groups()).len(), 2);
    assert_eq!(read(store.load("a".into())).layout, a.layout);
    let pins = read(store.workbench());
    assert_eq!(pins[0].id, "b");
    assert_eq!(pins[1].title, "成都·更新版");
    assert_eq!(pins[1].group, "个人的 ' 研究");
    read(store.move_shortcut("b".into(), false));
    assert_eq!(read(store.workbench())[0].id, "a");
    read(store.pin_workbench("b".into(), false));
    assert_eq!(read(store.load("b".into())).fields.get("/name"), "南昌");
    read(store.delete("a".into()));
    assert!(read(store.workbench()).is_empty());
    assert!(store.warnings.is_empty());
}

#[test]
fn catalog_search_is_literal_and_group_changes_preserve_live_links() {
    let dir = tempdir().unwrap();
    let store = Store::at(Some(dir.path().join("catalog.db"))).unwrap();
    read(store.save(panel("a", "广州"), Some(("历史数据".into(), Value::Null))));
    read(store.save(panel("b", "苏州"), None));
    read(store.save(panel("c", "杭州"), None));
    read(store.pin_workbench("a".into(), true));
    read(store.rename("a".into(), "  进度 50%_Test  ".into()));
    for id in ["a", "c"] {
        read(store.set_group(id.into(), "日报".into()));
    }
    let query = |text: &str, group: Option<&str>| {
        read(store.browse(0, 10, group.map(String::from), text.into())).items
    };
    assert_eq!(query("%", None).len(), 1);
    assert_eq!(query("_", None).len(), 1);
    assert_eq!(query("%_test", None)[0].title, "进度 50%_Test");
    assert_eq!(query("日报", None).len(), 2);
    assert_eq!(query("逐日统计", Some("日报")).len(), 2);
    assert!(query("苏州", Some("日报")).is_empty());
    assert!(query(" ' OR 1=1 --", None).is_empty());
    read(store.rename_group("日报".into(), "日报 2".into()));
    assert_eq!(read(store.workbench())[0].group, "日报 2");
    assert_eq!(read(store.workbench())[0].title, "进度 50%_Test");
    read(store.rename_group("日报 2".into(), "未分组".into()));
    assert_eq!(read(store.groups()), vec![("未分组".to_owned(), 3)]);
    assert_eq!(read(store.workbench())[0].id, "a");
    assert_eq!(read(store.load("a".into())).fields.get("/name"), "广州");
    assert_eq!(read(store.records("a".into(), 0, 3)).items.len(), 1);
    assert!(store.warnings.is_empty());
}

#[test]
fn card_folds_upgrade_old_layouts_and_do_not_rewrite_history() {
    let old = r#"{"hidden":["child"],"floating":[{"id":"a1","x":12.0,"y":44.0}]}"#;
    let mut layout: CanvasLayout = serde_json::from_str(old).unwrap();
    assert!(layout.folded.is_empty());
    assert_eq!(layout.floating[0].id, "a1");
    assert!(layout.hidden.contains("child"));
    let folder = tempdir().unwrap();
    let file = folder.path().join("folds.db");
    let mut initial = panel("a", "苏州");
    initial.layout = layout.clone();
    {
        let store = Store::at(Some(file.clone())).unwrap();
        read(store.save(initial.clone(), None));
        let db = Connection::open(&file).unwrap();
        db.execute("UPDATE panels SET updated_at=42", []).unwrap();
        layout.folded.insert("child".into(), CardFold::Summary);
        layout.folded.insert("a1".into(), CardFold::Title);
        read(store.save_layout("a".into(), layout.clone()));
        assert_eq!(
            db.query_row("SELECT updated_at FROM panels", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            42
        );
    }
    let store = Store::at(Some(file)).unwrap();
    let reopened = read(store.load("a".into()));
    assert_eq!(reopened.layout, layout);
    assert_eq!(reopened.ndjson, initial.ndjson);
    assert_eq!(reopened.fields.0, initial.fields.0);
}
