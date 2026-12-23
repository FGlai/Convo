use convo::{
    agent::{self, call, serve},
    runtime::{Engine, Owner, State},
};
use serde_json::{Value, json};
use std::io::Cursor;
fn ui() -> Engine {
    let mut e = Engine::default();
    e.owner = Owner::Mcp;
    e
}
const FORM: &str = concat!(
    "{\"id\":\"email\",\"type\":\"field\",\"props\":{\"label\":\"邮箱\",\"inputType\":\"input\",\"bind\":\"/email\"}}\n",
    "{\"id\":\"submit\",\"type\":\"button\",\"props\":{\"label\":\"提交\",\"confirm\":\"确认？\",\"actionId\":\"save\",\"context\":{\"mail\":\"@path:/email\"}}}\n"
);
#[test]
fn mcp_action_is_explicit_scoped_and_correlated() {
    let mut e = ui();
    let begin = call(&mut e, "ui_begin", &json!({"title":"Agent"})).unwrap();
    let id = &begin["streamId"];
    let r = call(
        &mut e,
        "ui_push",
        &json!({"streamId":id,"chunk":&FORM[..20]}),
    )
    .unwrap();
    assert_eq!(r["partial"], true);
    assert_eq!(r["nodeCount"], 0);
    call(
        &mut e,
        "ui_push",
        &json!({"streamId":id,"chunk":&FORM[20..]}),
    )
    .unwrap();
    call(&mut e, "ui_end", &json!({"streamId":id})).unwrap();
    e.stream.model.set("/email", json!("user@test.xyz"));
    e.stream.model.set("/private", json!("unrelated-draft"));
    e.action("submit").unwrap();
    let snap = call(&mut e, "ui_snapshot", &json!({"includeNodes":true}))
        .unwrap()
        .to_string();
    assert!(!snap.contains("user@test.xyz"));
    assert!(!snap.contains("unrelated-draft"));
    assert_eq!(
        call(&mut e, "ui_events", &json!({})).unwrap()["events"],
        json!([])
    );
    e.confirm();
    let read = call(&mut e, "ui_events", &json!({})).unwrap();
    assert_eq!(
        read["events"][0]["request"]["payload"],
        json!({"mail":"user@test.xyz"})
    );
    assert_eq!(read["events"][0]["request"]["actionId"], "save");
    assert_eq!(
        call(&mut e, "ui_events", &json!({"after":read["cursor"]})).unwrap()["events"],
        json!([])
    );
    assert!(call(&mut e, "ui_begin", &json!({})).is_err());
    assert!(call(&mut e, "ui_begin", &json!({"requestId":47})).is_err());
    let rid = &read["events"][0]["request"]["requestId"];
    let updated=call(&mut e,"ui_present",&json!({"requestId":rid,"ndjson":r#"{"id":"status","type":"alert","props":{"message":"已保存"}}"#})).unwrap();
    assert_eq!(updated["nodeCount"], 3);
    assert!(e.busy.is_none());
    assert_eq!(e.stream.model.get("/email"), "user@test.xyz");
    assert!(
        call(
            &mut e,
            "ui_present",
            &json!({"requestId":rid,"ndjson":FORM})
        )
        .is_err()
    );
}
#[test]
fn cancelling_request_emits_one_event_and_rejects_old_reply() {
    let mut e = ui();
    call(&mut e, "ui_present", &json!({"ndjson":FORM})).unwrap();
    e.action("submit").unwrap();
    e.confirm();
    let rid = e.busy.as_ref().unwrap().request_id;
    assert!(call(&mut e, "ui_cancel", &json!({"requestId":rid+1})).is_err());
    call(&mut e, "ui_cancel", &json!({"requestId":rid})).unwrap();
    assert_eq!(e.state, State::Stopped);
    assert!(call(&mut e, "ui_cancel", &json!({"requestId":rid})).is_err());
    assert!(call(&mut e, "ui_begin", &json!({"requestId":rid})).is_err());
    assert_eq!(e.events_after(1)["events"][0]["event"], "cancel");
}
#[test]
fn stream_mode_does_not_lose_errors_or_accept_wrong_lease() {
    let mut e = ui();
    let id = call(&mut e, "ui_begin", &json!({})).unwrap()["streamId"]
        .as_u64()
        .unwrap();
    assert!(call(&mut e, "ui_begin", &json!({})).is_err());
    assert!(call(&mut e, "ui_push", &json!({"streamId":id+1,"chunk":"bad"})).is_err());
    let reply = call(
        &mut e,
        "ui_push",
        &json!({"streamId":id,"chunk":format!("{{\n{FORM}")}),
    )
    .unwrap();
    assert_eq!(reply["errors"], 1);
    assert_eq!(reply["received"], 3);
    call(&mut e, "ui_cancel", &json!({"streamId":id})).unwrap();
    assert!(call(&mut e, "ui_end", &json!({"streamId":id})).is_err());
}
#[test]
fn stdio_is_line_delimited_json_rpc_and_notifications_are_silent() {
    let mut input = String::from("{{\n");
    for (id, method, params) in [
        (1, "tools/list", json!({})),
        (2, "initialize", json!({"protocolVersion":"2025-06-18"})),
        (0, "notifications/initialized", json!({})),
        (3, "tools/list", json!({})),
        (4, "tools/call", json!({"name":"ui_catalog"})),
        (
            5,
            "tools/call",
            json!({"name":"ui_begin","arguments":{"mode":"invalid"}}),
        ),
        (6, "does/not/exist", json!({})),
        (7, "ping", json!({})),
    ] {
        let mut msg = json!({"jsonrpc":"2.0","method":method,"params":params});
        if id > 0 {
            msg["id"] = json!(id);
        }
        input.push_str(&msg.to_string());
        input.push('\n');
    }
    let mut out = Vec::new();
    let mut engine = ui();
    serve(Cursor::new(input.as_bytes()), &mut out, |name, args| {
        call(&mut engine, name, args)
    })
    .unwrap();
    let msgs: Vec<Value> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(msgs.len(), 8);
    assert_eq!(msgs[0]["error"]["code"], -32700);
    assert_eq!(msgs[1]["error"]["code"], -32002);
    assert_eq!(msgs[2]["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(msgs[3]["result"]["tools"].as_array().unwrap().len(), 8);
    assert_eq!(
        msgs[4]["result"]["structuredContent"]["count"],
        convo::catalog::CATALOG.len()
    );
    assert_eq!(msgs[5]["result"]["isError"], true);
    assert_eq!(msgs[6]["error"]["code"], -32601);
    assert_eq!(msgs[7]["result"], json!({}));
}
#[test]
fn rejects_unexpected_fields_and_non_integer_ids() {
    let mut e = ui();
    for args in [
        json!({"mode":"merge"}),
        json!({"oops":false}),
        json!({"requestId":0}),
        json!({"requestId":1.2}),
        Value::Null,
    ] {
        assert!(call(&mut e, "ui_begin", &args).is_err());
    }
    assert_eq!(agent::tools()["tools"].as_array().unwrap().len(), 8);
}
#[test]
fn prompt_history_has_bounded_cursor() {
    let mut e = ui();
    for n in 0..70 {
        e.request_prompt(&format!("message {n}")).unwrap();
    }
    let history = e.events_after(0);
    assert_eq!(history["events"].as_array().unwrap().len(), 64);
    assert_eq!(history["cursor"], 70);
    assert_eq!(history["oldest"], 7);
    assert_eq!(history["events"][63]["text"], "message 69");
}
