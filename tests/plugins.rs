use convo::{
    actions, agent,
    analysis::Records,
    protocol::{Model, Node},
    runtime::{Engine, Owner, State},
    stream::{Origin, Stream},
    templates::{Library, Pack, Registry},
};
use serde_json::{Value, json};
use std::fs;

fn plugin() -> Value {
    json!({"schemaVersion":1, "templates":[{
        "id":"inventory", "name":"库存", "icon":"blocks", "aliases":["物料登记"], "agentVisible":true,
        "nodes":[
            {"id":"root","type":"card","props":{"title":"库存登记"}},
            {"id":"item","parentId":"root","type":"field","props":{"label":"名称","bind":"/item","value":"local-default"}},
            {"id":"qty","parentId":"root","type":"field","props":{"label":"数量","bind":"/qty","inputType":"number","min":1,"integer":true}},
            {"id":"submit","parentId":"root","type":"button","props":{"label":"记录","actionId":"save_local_form","required":["名称","数量"],"context":{"名称":"@path:/item","数量":"@path:/qty"}}},
            {"id":"stats","parentId":"root","type":"metric","props":{"sourceId":"submit","column":"数量","label":"合计","aggregate":"sum"}},
            {"id":"trend","parentId":"root","type":"chart","props":{"sourceId":"submit","x":"名称","y":"数量"}},
            {"id":"recent","parentId":"root","type":"table","props":{"sourceId":"submit","columns":["数量","名称"],"limit":1}}
        ]
    }]})
}

fn instance(id: &str) -> String {
    json!({"id":id, "type":"card","props":{"templateId":"inventory"}}).to_string()
}

#[test]
fn a_child_can_precede_a_plugin_instance_but_never_attach_to_a_field_or_exceed_depth() {
    let root = r#"{"id":"budget","type":"card","props":{"templateId":"ledger"}}"#;
    let mut stream = Stream::default();
    stream.append(&format!(r#"{{"id":"cap","parentId":"budget.stats","type":"metric","props":{{"label":"单笔最高","aggregate":"max","column":"金额（元）","sourceId":"budget.save"}}}}
{root}"#), Origin::Agent);
    assert_eq!(stream.trace.errors, 0);
    assert!(stream.forest.attached("cap"));
    assert!(stream.forest.issues().is_empty());
    assert_eq!(stream.forest.children("budget.stats")[0], "cap");
    for (parent, count) in [
        ("budget.amount", 1),
        ("budget.stats", convo::stream::MAX_DEPTH - 1),
    ] {
        let mut stream = Stream::default();
        let mut parent = parent.to_owned();
        for i in 0..count {
            let id = format!("section{i}");
            let line =
                json!({"id":id,"parentId":parent,"type":"card","props":{}}).to_string() + "\n";
            stream.push(line.as_bytes(), Origin::Agent);
            parent = id;
        }
        assert_eq!(stream.trace.errors, 0);
        stream.push(format!("{root}\n").as_bytes(), Origin::Agent);
        assert_eq!(stream.trace.errors, 1);
        assert!(!stream.forest.nodes.contains_key("budget"));
        assert!(stream.model.0.is_empty());
    }
}

#[test]
fn plugin_grouping_requires_the_right_date_control_and_chart_style() {
    let mut doc = plugin();
    let props = &mut doc["templates"][0]["nodes"][5]["props"];
    props["scope"] = json!("all");
    props["aggregate"] = json!("sum");
    props["bucket"] = json!("month");
    props["chartStyle"] = json!("bar");
    assert!(Pack::parse(&doc.to_string()).is_err());
    doc["templates"][0]["nodes"][5]["props"]["bucket"] = json!("category");
    Pack::parse(&doc.to_string()).unwrap();
    doc["templates"][0]["nodes"][5]["props"]["chartStyle"] = json!("unsupported");
    assert!(Pack::parse(&doc.to_string()).is_err());
}

#[test]
fn drop_in_plugins_refresh_without_a_rebuild_and_private_templates_remain_local() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("catalog.convo.json");
    let mut lib = Library::open(dir.path().to_owned());
    assert!(lib.plugins.by_name("inventory").is_none());
    let mut private = plugin();
    private["templates"][0]
        .as_object_mut()
        .unwrap()
        .remove("agentVisible");
    fs::write(&path, private.to_string()).unwrap();
    fs::write(dir.path().join("bad.convo.json"), "invalid").unwrap();
    lib.refresh();
    assert_eq!(lib.skipped, 1);
    assert!(lib.plugins.for_agent("inventory").is_none());
    assert!(!lib.plugins.manifest().to_string().contains("库存"));
    let template = lib.plugins.by_name("物料登记").unwrap();
    let mut local = Engine::default();
    local.insert_template(template).unwrap();
    assert_eq!(local.stream.forest.visible_count(), 7);
    let old = local.stream.forest.snapshot();
    fs::write(&path, plugin().to_string()).unwrap();
    lib.refresh();
    assert!(lib.plugins.for_agent("inventory").is_some());
    fs::remove_file(path).unwrap();
    lib.refresh();
    assert!(lib.plugins.by_name("inventory").is_none());
    let restored = Stream::from_snapshot(&old, local.stream.model).unwrap();
    assert_eq!(restored.forest.snapshot(), old);
}

#[test]
fn mcp_discovers_and_invokes_plugins_without_receiving_local_submissions() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("one.convo.json"), plugin().to_string()).unwrap();
    let mut engine = Engine::default();
    engine.owner = Owner::Mcp;
    engine.stream.plugins.reload(&[dir.path()]);
    let catalog = agent::call(&mut engine, "ui_catalog", &json!({})).unwrap();
    assert!(catalog["plugins"].to_string().contains("inventory"));
    assert!(!catalog.to_string().contains("local-default"));
    let view = agent::call(
        &mut engine,
        "ui_present",
        &json!({"ndjson":instance("stock")}),
    )
    .unwrap();
    assert_eq!(view["nodeCount"], 7);
    assert_eq!(
        engine.stream.forest.nodes["stock.stats"].text("sourceId"),
        "stock.submit"
    );
    engine
        .stream
        .model
        .set("/stock/item", json!("private-input"));
    for invalid in [json!("-"), json!(0), json!(-1), json!(0.5)] {
        engine.stream.model.set("/stock/qty", invalid);
        assert!(engine.action("stock.submit").is_err());
        assert!(engine.confirmation.is_none());
    }
    engine.stream.model.set("/stock/qty", json!(3));
    engine.action("stock.submit").unwrap();
    let req = engine.confirmation.clone().unwrap();
    engine.confirm();
    assert!(engine.finish_local_form(req.request_id, true));
    assert!(engine.events.is_empty());
    assert!(!engine.snapshot(true).to_string().contains("private-input"));
    let second = format!("{}\n{}", instance("stock"), instance("another"));
    let view = agent::call(
        &mut engine,
        "ui_present",
        &json!({"mode":"append","ndjson":second}),
    )
    .unwrap();
    assert_eq!(view["nodeCount"], 14);
    assert_eq!(engine.stream.model.get("/stock/item"), "private-input");
    assert_eq!(engine.stream.model.get("/another/item"), "local-default");
    let labelled = actions::display_fields(&engine.stream.forest, &engine.stream.model);
    assert_eq!(labelled["名称"], "private-input");
    assert_eq!(labelled["名称（2）"], "local-default");
    assert_eq!(actions::required_bindings(&engine.stream.forest).len(), 4);
}

#[test]
fn invalid_plugins_and_namespace_collisions_cannot_partially_change_the_page() {
    for (pointer, bad) in [
        ("/schemaVersion", json!(2)),
        ("/templates/0/id", json!("../file")),
        ("/templates/0/icon", json!("../../icon")),
        ("/templates/0/nodes/1/parentId", json!("missing")),
        ("/templates/0/nodes/1/id", json!("qty")),
        ("/templates/0/nodes/3/props/actionId", json!("mcp:external")),
        ("/templates/0/nodes/3/props/required", json!(["missing"])),
        (
            "/templates/0/nodes/3/props/context/数量",
            json!("@path:/other"),
        ),
        ("/templates/0/nodes/4/props/sourceId", json!("foreign")),
        ("/templates/0/nodes/4/props/sourceId", json!("recent")),
        ("/templates/0/nodes/4/props/column", json!("不存在")),
        ("/templates/0/nodes/5/props/x", json!("不存在")),
        ("/templates/0/nodes/5/props/y", json!("不存在")),
        ("/templates/0/nodes/6/props/columns", json!(["不存在"])),
        ("/templates/0/nodes/4/props/aggregate", json!("eval")),
    ] {
        let mut doc = plugin();
        *doc.pointer_mut(pointer).unwrap() = bad;
        assert!(Pack::parse(&doc.to_string()).is_err(), "{pointer}");
    }
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("one.convo.json"), plugin().to_string()).unwrap();
    let mut stream = Stream::default();
    stream.plugins.reload(&[dir.path()]);
    stream.append(
        r#"{"id":"stock.qty","type":"text","props":{"text":"keep"}}"#,
        Origin::Agent,
    );
    stream.append(&instance("stock"), Origin::Agent);
    assert_eq!(stream.trace.errors, 1);
    assert!(stream.model.0.is_empty());
    assert_eq!(stream.forest.nodes["stock.qty"].text("text"), "keep");
    assert!(!stream.forest.nodes.contains_key("stock"));
}

#[test]
fn progress_tracks_only_switches_and_ambiguous_columns_are_rejected() {
    let mut doc = plugin();
    doc["templates"][0]["nodes"][4] = json!({
        "id":"progress","parentId":"root","type":"progress",
        "props":{"aggregate":"completion","context":{"完成":"@path:/item"}}
    });
    assert!(Pack::parse(&doc.to_string()).is_err());
    doc["templates"][0]["nodes"][1] = json!({
        "id":"done","parentId":"root","type":"toggle",
        "props":{"label":"完成","bind":"/item"}
    });
    let pack = Pack::parse(&doc.to_string()).unwrap();
    let progress = &pack.templates[0].nodes()[4];
    let mut model = Model::default();
    assert_eq!(model.progress(progress), 0.);
    model.set("/item", json!(true));
    assert_eq!(model.progress(progress), 100.);
    doc["templates"][0]["nodes"][4] = json!({
        "id":"original","parentId":"root","type":"table",
        "props":{"columns":["数量","数量","名称"],"rows":[[1,2,"示例"]]}
    });
    doc["templates"][0]["nodes"][5]["props"]["sourceId"] = json!("original");
    assert!(Pack::parse(&doc.to_string()).is_err());
}

#[test]
fn local_views_use_only_matching_saved_rows_and_never_mutate_the_wire_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("one.convo.json"), plugin().to_string()).unwrap();
    let mut stream = Stream::default();
    stream.plugins.reload(&[dir.path()]);
    stream.append(&instance("stock"), Origin::Agent);
    let rows = |name: &str, qty: i64| {
        let mut model = Model::default();
        model.set("/stock/item", json!(name));
        model.set("/stock/qty", json!(qty));
        model
    };
    let mut records = Records::default();
    records.0.insert(
        "stock.submit".into(),
        vec![rows("螺丝", 2), rows("垫片", 5)],
    );
    records
        .0
        .insert("another.submit".into(), vec![rows("不相关", 100)]);
    let render = |mut n: Node| {
        records
            .populate(&mut n, &stream.forest, &stream.model)
            .unwrap();
        n
    };
    for (op, expected) in [
        ("sum", "7"),
        ("average", "3.5"),
        ("min", "2"),
        ("max", "5"),
        ("count", "2"),
    ] {
        let mut n = stream.forest.nodes["stock.stats"].clone();
        n.props.insert("aggregate".into(), json!(op));
        assert_eq!(render(n).text("value"), expected);
    }
    let chart = render(stream.forest.nodes["stock.trend"].clone());
    assert_eq!(chart.array("data")[1]["label"], "垫片");
    assert_eq!(chart.array("data")[1]["value"], 5.0);
    let table = render(stream.forest.nodes["stock.recent"].clone());
    assert_eq!(table.array("rows"), &[json!([5, "垫片"])]);
    assert!(!stream.forest.snapshot().contains("垫片"));
}

#[test]
fn static_table_and_live_numeric_inputs_can_drive_metrics_without_a_model() {
    let mut stream = Stream::default();
    stream.append(r#"{"id":"table","type":"table","props":{"columns":["a","b"],"rows":[["A",1],["B",2],["C",null]]}}
{"id":"mean","type":"metric","props":{"label":"均值","sourceId":"table","aggregate":"average","column":"b","precision":2}}
{"id":"chart","type":"chart","props":{"sourceId":"table","x":"a","y":"b"}}
{"id":"live","type":"metric","props":{"label":"总额","aggregate":"sum","context":{"a":"@path:/a","b":"@path:/b"}}}"#, Origin::Agent);
    assert_eq!(stream.trace.errors, 0);
    stream.model.set("/a", json!(0.1));
    stream.model.set("/b", json!(0.2));
    let field = |id: &str| {
        let mut n = stream.forest.nodes[id].clone();
        Records::default()
            .populate(&mut n, &stream.forest, &stream.model)
            .unwrap();
        n
    };
    assert_eq!(field("mean").text("value"), "1.50");
    assert_eq!(field("live").text("value"), "0.3");
    assert_eq!(field("chart").array("data").len(), 2);
    let mut n = stream.forest.nodes["mean"].clone();
    n.props.insert("limit".into(), json!(2));
    Records::default()
        .populate(&mut n, &stream.forest, &stream.model)
        .unwrap();
    assert_eq!(n.text("value"), "2.00");
}

#[test]
fn calendar_fields_validate_real_dates_and_24_hour_times() {
    for (kind, value, ok) in [
        ("date", "2024-02-29", true),
        ("date", "2025-02-29", false),
        ("date", "2026-13-01", false),
        ("datetime", "2026-01-01 23:59", true),
        ("datetime", "2026-01-01 24:00", false),
        ("datetime", "2026-01-01", false),
    ] {
        let node = json!({"id":"day","type":"field","props":{"label":"时间","inputType":kind,"value":value,"bind":"/day"}});
        assert_eq!(Node::parse(&node.to_string()).is_ok(), ok, "{value}");
    }
}

#[test]
fn independent_append_transcript_contains_actual_ids_without_expanding_local_defaults() {
    let registry = Registry::default();
    let plugin = registry.by_name("visitors").unwrap();
    let mut engine = Engine::default();
    engine.clear_for_model("model");
    let id = engine.begin_append().unwrap();
    let directive =
        json!({"id":"visitors","type":"card","props":{"templateId":plugin.id}}).to_string();
    engine.external_chunk(id, directive.as_bytes()).unwrap();
    engine.end_external(id, true, "").unwrap();
    assert_eq!(engine.state, State::Done);
    let reply = engine.stream.take_append_transcript().unwrap();
    assert_eq!(reply.lines().count(), 1);
    let node = Node::parse(&reply).unwrap();
    assert_eq!(node.id, engine.stream.forest.roots()[0]);
    assert_ne!(node.id, "visitors");
    assert_eq!(node.text("templateId"), plugin.id);
}

#[test]
fn appended_plugins_keep_member_ids_and_bindings_even_for_forward_references() {
    let mut engine = Engine::default();
    engine.clear_for_model("model");
    let id = engine.begin_append().unwrap();
    let response = r#"{"id":"extra","type":"metric","props":{"label":"数量","sourceId":"form.save","aggregate":"count"}}
{"id":"form","type":"card","props":{"templateId":"expenses"}}
{"id":"live","type":"metric","parentId":"form","props":{"label":"输入","aggregate":"sum","context":{"a":"@path:/form/amount"}}}
{"id":"form.amount","type":"field","parentId":"form.details","props":{"label":"新名称","inputType":"number","bind":"/form/amount"}}"#;
    engine.external_chunk(id, response.as_bytes()).unwrap();
    engine.end_external(id, true, "").unwrap();
    let reply = engine.stream.take_append_transcript().unwrap();
    let mapped: Vec<_> = reply.lines().map(|s| Node::parse(s).unwrap()).collect();
    let root = &mapped[1].id;
    assert_eq!(engine.stream.trace.errors, 0);
    assert_eq!(mapped[0].text("sourceId"), format!("{root}.save"));
    let amount = &engine.stream.forest.nodes[&format!("{root}.amount")];
    assert_eq!(amount.text("label"), "新名称");
    assert_eq!(amount.text("bind"), format!("/{root}/amount"));
    engine.stream.model.set(amount.text("bind"), json!(10));
    assert_eq!(engine.stream.model.resolve(&mapped[2])["a"], 10);
    assert!(!reply.contains("报销人"));
}

#[test]
fn capture_a_page_as_a_reusable_plugin_without_drafts_defaults_or_records() {
    let dir = tempfile::tempdir().unwrap();
    let mut lib = Library::open(dir.path().to_owned());
    let mut stream = Stream::default();
    stream.append(r#"{"id":"n1","type":"field","props":{"label":"单价","inputType":"number","bind":"/old/value","value":12345}}
{"id":"save","type":"button","props":{"label":"保存","actionId":"save_local_form","context":{"金额":"@path:/old/value"}}}
{"id":"avg","type":"metric","props":{"label":"均价","sourceId":"save","column":"金额","aggregate":"average"}}
{"id":"done","type":"toggle","props":{"label":"完成","bind":"/old/done","value":true}}"#, Origin::Agent);
    stream.model.set("/old/value", json!(98765));
    let before = stream.forest.snapshot();
    lib.save_page_plugin("我的工具", &stream.forest, false)
        .unwrap();
    let file = dir.path().join("我的工具.convo.json");
    let text = fs::read_to_string(&file).unwrap();
    for value in ["98765", "12345", "/old/"] {
        assert!(!text.contains(value));
    }
    assert!(
        lib.save_page_plugin("我的工具", &stream.forest, true)
            .is_err()
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), text);
    assert!(
        lib.save_page_plugin("../file", &stream.forest, true)
            .is_err()
    );
    assert_eq!(stream.forest.snapshot(), before);
    let mut engine = Engine::default();
    let tool = lib.plugins.by_name("我的工具").unwrap();
    assert!(lib.plugins.for_agent(&tool.id).is_none());
    engine.insert_template(tool).unwrap();
    let f = &engine.stream.forest;
    assert_eq!(f.visible_count(), 5);
    assert_eq!(engine.stream.model.0.len(), 2);
    assert!(
        engine
            .stream
            .model
            .0
            .values()
            .all(|v| v == "" || v == false)
    );
    let metric = f.iter().find(|n| n.text("label") == "均价").unwrap();
    let save = &f.nodes[metric.text("sourceId")];
    assert_eq!(engine.stream.model.resolve(save)["金额"], "");
    lib.save_page_plugin("再次保存", f, true).unwrap();
    let public = lib.plugins.by_name("再次保存").unwrap();
    assert!(lib.plugins.for_agent(&public.id).is_some());
    assert_eq!(public.nodes().len(), 5);
    let mut foreign = Stream::default();
    foreign.append(
        r#"{"id":"i","type":"button","props":{"label":"外部","actionId":"mcp:external"}}"#,
        Origin::Agent,
    );
    assert!(
        lib.save_page_plugin("拒绝外部按钮", &foreign.forest, true)
            .is_err()
    );
    assert!(!dir.path().join("拒绝外部按钮.convo.json").exists());
}
