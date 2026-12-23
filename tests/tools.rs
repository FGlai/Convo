//! Drive another copy of this very binary as an independent MCP server.
//! No third-party process is installed or required for these tests.
use convo::{
    actions::Request,
    model::Output,
    runtime::{Engine, State},
    stream::{Origin, Stream},
    tools::{self, ToolConfig},
};
use serde_json::{Value, json};
use std::{
    fs,
    sync::atomic::{AtomicUsize, Ordering},
};
static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn load(data: Value) -> Result<ToolConfig, String> {
    let number = COUNTER.fetch_add(1, Ordering::SeqCst);
    let file =
        std::env::temp_dir().join(format!("convo-test-{}-{number}.json", std::process::id()));
    fs::write(&file, data.to_string()).unwrap();
    let config = ToolConfig::load(&file);
    fs::remove_file(file).unwrap();
    config
}
fn config() -> ToolConfig {
    load(
        json!({"command":env!("CARGO_BIN_EXE_convo"),"args":["--mcp","--headless"],
        "allowedTools":["ui_snapshot","missing"],"timeoutSeconds":3}),
    )
    .unwrap()
}
fn request(name: &str) -> Request {
    Request {
        node_id: "query".into(),
        action_id: format!("mcp:{name}"),
        payload: Default::default(),
        confirm: String::new(),
        request_id: 7,
    }
}
fn invoke(config: ToolConfig, request: Request) -> Result<Stream, String> {
    let connection = tools::connect(config, request);
    let mut stream = Stream::default();
    loop {
        match connection.events.recv_blocking().unwrap() {
            Output::Status(_) => {}
            Output::Chunk(data) => stream.push(&data, Origin::Action),
            Output::End(status) => {
                status?;
                stream.finish(Origin::Action);
                return Ok(stream);
            }
        }
    }
}

#[test]
fn client_negotiates_lists_invokes_and_displays_plain_tool_output_as_text() {
    let stream = invoke(config(), request("ui_snapshot")).unwrap();
    assert_eq!(stream.trace.errors, 0);
    let n = &stream.forest.nodes["tool-7"];
    let value: Value = serde_json::from_str(n.text("text")).unwrap();
    assert_eq!(value["nodeCount"], 0);
    assert_eq!(value["state"], "ready");
}

#[test]
fn untrusted_tool_name_and_unknown_remote_tool_are_rejected() {
    let err = invoke(config(), request("ui_catalog")).err().unwrap();
    assert!(err.contains("未获允许"));
    let err = invoke(config(), request("missing")).err().unwrap();
    assert!(err.contains("未提供"));
    let mut invalid = request("ui_snapshot");
    invalid.payload.insert("unknown".into(), json!(true));
    assert!(
        invoke(config(), invalid)
            .err()
            .unwrap()
            .contains("返回失败")
    );
}

#[test]
fn invalid_tool_configs_never_start_a_process() {
    for data in [
        json!({"command":"relative.exe","allowedTools":["x"]}),
        json!({"command":env!("CARGO_BIN_EXE_convo"),"allowedTools":[]}),
        json!({"command":env!("CARGO_BIN_EXE_convo"),"allowedTools":["*"]}),
        json!({"command":env!("CARGO_BIN_EXE_convo"),"allowedTools":["x"],"timeoutSeconds":0}),
        json!({"command":env!("CARGO_BIN_EXE_convo"),"allowedTools":["x"],"passEnv":["A=B"]}),
        json!({"command":env!("CARGO_BIN_EXE_convo"),"allowedTools":["x"],"secret":"not allowed"}),
    ] {
        assert!(load(data).is_err());
    }
}

#[test]
fn model_cannot_bypass_operator_confirmation_or_modify_tool_arguments() {
    let mut e = Engine::default();
    e.insert(include_str!("../examples/tool-form.ndjson"), Origin::Editor)
        .unwrap();
    assert!(e.action("inspect").is_err());
    e.allowed_tools = vec!["project_status".into()];
    e.stream.model.set("/other", json!("local"));
    e.action("inspect").unwrap();
    assert!(e.busy.is_none());
    assert!(
        e.confirmation
            .as_ref()
            .unwrap()
            .confirm
            .contains("project_status")
    );
    e.dismiss();
    assert!(e.last_request.is_none());
    e.action("inspect").unwrap();
    e.stream.model.set("/project", json!("changed"));
    e.confirm();
    assert_eq!(e.state, State::Waiting);
    assert_eq!(e.busy.as_ref().unwrap().payload["project"], "Convo");
    assert_eq!(e.busy.as_ref().unwrap().payload.len(), 1);
    let id = e
        .begin_external(e.owner, "", false, e.busy.as_ref().map(|r| r.request_id))
        .unwrap();
    e.interrupt();
    assert!(e.external_chunk(id, b"too late").is_err());
}
