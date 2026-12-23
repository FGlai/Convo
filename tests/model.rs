use convo::{
    actions::Request,
    model::{self, ApiProvider, Config, Input, Output, Sse},
    protocol::Kind,
    stream::{Origin, Stream},
};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

fn config(endpoint: &str) -> Config {
    Config {
        endpoint: endpoint.into(),
        model: "local-test".into(),
        api_key_env: "".into(),
        timeout_seconds: 5,
    }
}
fn payload(s: &str) -> String {
    format!(
        "data: {}\r\n\r\n",
        json!({"choices":[{"delta":{"content":s}}]})
    )
}
fn message() -> String {
    [
        ": keep-alive\r\n\r\n".to_owned(),
        payload(r#"{"id":"t","type":"text","props":{"text":"流"#),
        payload("式中文 🌊\\\"字\\\"\"}}\n"),
        "data: [DONE]\r\n\r\n".into(),
    ]
    .concat()
}
#[test]
fn config_rejects_embedded_credentials_and_cleartext_remotes() {
    for url in [
        "not-an-url",
        "http://example.com",
        concat!("https://", "example:fixture", "@provider.test"),
        "https://provider.test?key=value",
        "file:///abc",
        "data:text/plain,hello",
    ] {
        assert!(config(url).validate().is_err(), "{url}");
    }
    for url in [
        "https://api.example.com/v1/chat/completions",
        "http://localhost:1234",
        "http://127.0.0.1:9876",
        "http://[::1]:11434",
    ] {
        assert!(config(url).validate().is_ok(), "{url}");
    }
    let mut c = config("https://example.com");
    c.api_key_env = "BAD=abc".into();
    assert!(c.validate().is_err());
    c.api_key_env = "MODEL_TOKEN".into();
    c.timeout_seconds = 0;
    assert!(c.validate().is_err());
    c.timeout_seconds = 90;
    c.model = " ".into();
    assert!(c.validate().is_err());
    for text in [
        include_str!("../examples/model.local.json"),
        include_str!("../examples/model.remote.json"),
    ] {
        let cfg: Config = serde_json::from_str(text).unwrap();
        assert!(cfg.validate().is_ok());
    }
}
#[test]
fn deepseek_base_urls_resolve_to_the_official_chat_completions_endpoint() {
    for address in [
        "https://api.deepseek.com",
        "https://api.deepseek.com/",
        "https://api.deepseek.com/v1",
        "https://api.deepseek.com/v1/",
        model::DEEPSEEK_ENDPOINT,
    ] {
        assert_eq!(
            config(address).validate().unwrap().as_str(),
            model::DEEPSEEK_ENDPOINT
        );
    }
    for address in [
        "https://api.deepseek.com/v1/chat/completions",
        "https://api.deepseek.com:8443/v1",
        "https://api.deepseek.com/anthropic",
        "https://api.deepseek.com.example.test/v1",
        "http://127.0.0.1:8000/v1",
    ] {
        assert_eq!(config(address).validate().unwrap().as_str(), address);
    }
}

#[test]
fn session_key_is_redacted_and_retained_only_for_the_same_endpoint() {
    let cfg = config("https://api.deepseek.com/chat/completions");
    let key = "sk-offline-fixture";
    let provider = ApiProvider::for_session(cfg.clone(), key, None).unwrap();
    assert!(provider.has_session_key());
    assert!(!format!("{provider:?}").contains(key));
    assert!(
        !serde_json::to_string(provider.config())
            .unwrap()
            .contains(key)
    );
    assert!(
        ApiProvider::for_session(cfg.clone(), "", Some(&provider))
            .unwrap()
            .has_session_key()
    );

    let mut other = cfg;
    other.endpoint = "https://example.test/v1/chat/completions".into();
    assert!(
        !ApiProvider::for_session(other, "", Some(&provider))
            .unwrap()
            .has_session_key()
    );
}

#[test]
fn incremental_sse_preserves_unicode_and_ndjson_boundaries() {
    let raw = message();
    for size in 1..=raw.len() {
        let mut d = Sse::default();
        let mut stream = Stream::default();
        for chunk in raw.as_bytes().chunks(size) {
            for s in d.push(chunk).unwrap() {
                stream.push(s.as_bytes(), Origin::Agent);
            }
        }
        assert!(d.ended);
        assert_eq!(stream.forest.nodes["t"].text("text"), "流式中文 🌊\"字\"");
        assert_eq!(stream.trace.errors, 0);
    }
}
#[test]
fn sse_rejects_broken_oversized_and_error_frames() {
    for bad in [
        "data: not json\n\n",
        "data: {\"error\":{\"message\":\"secret\"}}\n\n",
        "data: {\"choices\":[{\"finish_reason\":\"length\"}]}\n\n",
    ] {
        assert!(
            !Sse::default()
                .push(bad.as_bytes())
                .unwrap_err()
                .contains("secret")
        );
    }
    assert!(Sse::default().push(&vec![b'a'; 1024 * 1024 + 1]).is_err());
    assert!(Sse::default().push(b"data: \xff\n\n").is_err());
}

fn local_server(
    status: &'static str,
    content_type: &'static str,
    body: String,
    delay: Duration,
) -> (Config, mpsc::Receiver<Value>, thread::JoinHandle<()>) {
    let tcp = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let cfg = config(&format!(
        "http://{}/v1/chat/completions",
        tcp.local_addr().unwrap()
    ));
    let (sent, rx) = mpsc::channel();
    let handle = thread::spawn(move || {
        let (mut sock, _) = tcp.accept().unwrap();
        sock.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut reader = BufReader::new(&sock);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert!(line.starts_with("POST /v1/chat/completions "));
        let mut len = 0;
        loop {
            line.clear();
            reader.read_line(&mut line).unwrap();
            if line == "\r\n" || line.is_empty() {
                break;
            }
            if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                len = n.trim().parse().unwrap();
            }
        }
        let mut data = vec![0u8; len];
        reader.read_exact(&mut data).unwrap();
        let _ = sent.send(serde_json::from_slice(&data).unwrap());
        thread::sleep(delay);
        let head = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        if sock.write_all(head.as_bytes()).is_ok() {
            for part in body.as_bytes().chunks(7) {
                if sock.write_all(part).is_err() {
                    break;
                }
            }
        }
    });
    (cfg, rx, handle)
}
fn receive(conn: model::Connection) -> Result<Stream, String> {
    let mut stream = Stream::default();
    loop {
        match conn.events.recv_blocking().map_err(|_| "disconnected")? {
            Output::Status(_) => {}
            Output::Chunk(bytes) => stream.push(&bytes, Origin::Agent),
            Output::End(status) => {
                status?;
                stream.finish(Origin::Agent);
                return Ok(stream);
            }
        }
    }
}

#[test]
fn real_loopback_chat_completion_and_action_roundtrip() {
    let (cfg, rx, server) = local_server(
        "200 OK",
        "text/event-stream; charset=utf-8",
        message(),
        Duration::ZERO,
    );
    let result = receive(model::connect(cfg, Input::Prompt("生成表单".into()))).unwrap();
    server.join().unwrap();
    let req = rx.recv().unwrap();
    assert_eq!(req["model"], "local-test");
    assert_eq!(req["stream"], true);
    assert!(
        req["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("NDJSON")
    );
    assert_eq!(req["messages"][1]["content"], "生成表单");
    assert_eq!(result.forest.nodes["t"].kind, Kind::Text);
    let response=json!({"choices":[{"message":{"content":"{\"id\":\"ok\",\"type\":\"alert\",\"props\":{\"message\":\"收到了\"}}"}}]}).to_string();
    let (cfg, rx, server) = local_server("200 OK", "application/json", response, Duration::ZERO);
    let req = Request {
        request_id: 2,
        node_id: "send".into(),
        action_id: "submit".into(),
        payload: serde_json::from_value(json!({"name":"Wang"})).unwrap(),
        confirm: "secret".into(),
    };
    let output = receive(model::connect(cfg, Input::Action(req))).unwrap();
    server.join().unwrap();
    let body = rx.recv().unwrap();
    let submitted: Value =
        serde_json::from_str(body["messages"][1]["content"].as_str().unwrap()).unwrap();
    assert_eq!(submitted["request"]["payload"], json!({"name":"Wang"}));
    assert!(submitted["request"].get("confirm").is_none());
    assert_eq!(output.forest.nodes["ok"].text("message"), "收到了");
}

#[test]
fn plain_text_answers_arrive_before_the_last_chunk() {
    let text = "一加一等于 \"二\"。";
    let (cfg, _, server) = local_server(
        "200 OK",
        "text/event-stream",
        [
            payload("一加一"),
            payload("等于 \"二\"。"),
            "data: [DONE]\n\n".into(),
        ]
        .concat(),
        Duration::ZERO,
    );
    let connection = model::connect(cfg, Input::Prompt("1+1".into()));
    let mut stream = Stream::default();
    let mut partial = false;
    loop {
        match connection.events.recv_blocking().unwrap() {
            Output::Status(_) => {}
            Output::Chunk(bytes) => {
                stream.push(&bytes, Origin::Agent);
                partial |= stream.partial().ends_with("一加一");
            }
            Output::End(result) => {
                result.unwrap();
                break;
            }
        }
    }
    server.join().unwrap();
    assert!(partial);
    assert_eq!(stream.trace.received, 1);
    assert_eq!(stream.last_prose(), Some(text));
}

#[test]
fn direct_ndjson_response_reuses_error_recovery() {
    let (cfg, _, server) = local_server(
        "200 OK",
        "application/x-ndjson",
        "{broken}\n{\"id\":\"ok\",\"type\":\"text\",\"props\":{\"text\":\"正常\"}}\n".into(),
        Duration::ZERO,
    );
    let stream = receive(model::connect(cfg, Input::Prompt("test".into()))).unwrap();
    server.join().unwrap();
    assert_eq!(stream.trace.errors, 1);
    assert_eq!(stream.forest.nodes["ok"].text("text"), "正常");
}

#[test]
fn api_errors_truncated_streams_and_empty_output_are_visible() {
    for (status, mime, data, match_text) in [
        (
            "401 Unauthorized",
            "application/json",
            "would leak secrets".to_string(),
            "401",
        ),
        (
            "404 Not Found",
            "application/json",
            "would leak secrets".to_string(),
            "HTTP 404，请核对完整的 Chat Completions 地址和模型名称",
        ),
        (
            "200 OK",
            "text/event-stream",
            payload("{unclosed"),
            "结束标志",
        ),
        (
            "200 OK",
            "text/event-stream",
            "data: [DONE]\n\n".to_string(),
            "未输出",
        ),
        (
            "200 OK",
            "application/json",
            "{}".to_string(),
            "message.content",
        ),
    ] {
        let (cfg, _, server) = local_server(status, mime, data, Duration::ZERO);
        let err = receive(model::connect(cfg, Input::Prompt("test".into())))
            .err()
            .unwrap();
        server.join().unwrap();
        assert!(err.contains(match_text));
        assert!(!err.contains("secret"));
    }
}

#[test]
fn abort_while_waiting_for_headers_returns_before_server_finishes() {
    let (cfg, rx, server) = local_server(
        "200 OK",
        "text/event-stream",
        message(),
        Duration::from_millis(1100),
    );
    let conn = model::connect(cfg, Input::Prompt("cancel".into()));
    rx.recv_timeout(Duration::from_secs(4)).unwrap();
    let start = Instant::now();
    conn.cancel();
    let err = receive(conn).err().unwrap();
    assert!(start.elapsed() < Duration::from_millis(800));
    assert!(err.contains("中断"));
    server.join().unwrap();
}
