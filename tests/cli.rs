use serde_json::{Value, json};
use std::{
    fs,
    process::{Command, Output},
};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_convo"))
        .args(args)
        .output()
        .unwrap()
}
#[test]
fn help_and_invalid_launch_modes_have_predictable_exit_codes() {
    let usage = run(&["--help"]);
    assert!(usage.status.success());
    let help = String::from_utf8(usage.stdout).unwrap();
    assert!(help.contains("Convo — Chat once. Reuse always"));
    for option in [
        "--desktop",
        "--workspace",
        "--list-clis",
        "--cli",
        "--cli-model",
        "--bar",
        "--mcp",
        "--mcp-config",
        "--tools",
        "--model",
        "--validate",
        "--templates",
        "--diagnostics",
        "--license",
    ] {
        assert!(help.contains(option), "{option}")
    }
    for args in [
        vec!["--validate"],
        vec!["--prompt", "hello"],
        vec!["--cli-model", "alone"],
        vec!["--cli", "unknown"],
        vec!["--cli", "codex", "--mcp"],
        vec!["--cli", "qwen", "--model", "examples/model.local.json"],
        vec!["--headless"],
        vec!["--model"],
        vec!["--scene", "not-a-scene"],
        vec!["--speed", "crazy"],
        vec!["--file", "missing.ndjson"],
        vec!["--mcp", "--file", "scene.ndjson"],
        vec!["--mcp", "--mcp-config"],
        vec!["--model", "examples/model.local.json", "--mcp"],
        vec!["--tools", "bad-config.json"],
        vec!["--unknown"],
    ] {
        let out = run(&args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(!out.stderr.is_empty());
        assert!(out.stdout.is_empty())
    }
}

#[test]
fn version_license_and_build_information_agree() {
    let license = run(&["--license"]);
    assert!(license.status.success());
    assert_eq!(license.stdout, include_bytes!("../LICENSE"));
    let build = run(&["--build-info"]);
    assert!(build.status.success());
    let metadata: Value = serde_json::from_slice(&build.stdout).unwrap();
    assert_eq!(metadata["product"], "Convo");
    assert_eq!(metadata["license"], "AGPL-3.0-only");
    assert_eq!(metadata["version"], env!("CARGO_PKG_VERSION"));
    let version = run(&["--version"]);
    assert_eq!(
        String::from_utf8(version.stdout).unwrap().trim(),
        concat!("Convo ", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn portable_mcp_config_references_only_this_executable_and_stdio() {
    let output = run(&["--mcp-config"]);
    assert!(output.status.success() && output.stderr.is_empty());
    let cfg: Value = serde_json::from_slice(&output.stdout).unwrap();
    let command = cfg["mcpServers"]["convo"]["command"].as_str().unwrap();
    assert_eq!(
        fs::canonicalize(command).unwrap(),
        fs::canonicalize(env!("CARGO_BIN_EXE_convo")).unwrap()
    );
    assert_eq!(
        cfg,
        json!({"mcpServers":{"convo":{"command":command,"args":["--mcp"]}}})
    );
}

#[test]
fn offline_validate_reports_counts_and_validity_including_unterminated_input() {
    let raw = run(&["--file", "assets/scenes/revenue.ndjson", "--validate"]);
    assert!(raw.status.success());
    let summary: Value = serde_json::from_slice(&raw.stdout).unwrap();
    assert_eq!(summary["state"], "done");
    assert_eq!(summary["nodeCount"], 20);
    assert_eq!(summary["errors"], 0);
    let tmp = std::env::temp_dir().join(format!("convo-{}-验证.NDJSON", std::process::id()));
    fs::write(
        &tmp,
        concat!(
            "\u{feff}{bad}\r\n",
            "{\"id\":\"unknown\",\"type\":\"cmd\",\"props\":{}}\r\n",
            "{\"id\":\"ok\",\"type\":\"text\",\"props\":{\"text\":\"✅\"}}"
        ),
    )
    .unwrap();
    let raw = run(&[tmp.to_str().unwrap(), "--validate"]);
    fs::remove_file(&tmp).unwrap();
    assert_eq!(raw.status.code(), Some(1));
    let summary: Value = serde_json::from_slice(&raw.stdout).unwrap();
    assert_eq!(summary["state"], "failed");
    assert_eq!(summary["received"], 3);
    assert_eq!(summary["nodeCount"], 3);
    assert_eq!(summary["errors"], 2);
    assert_eq!(summary["partial"], false);
    assert!(!raw.stderr.is_empty());
}

#[test]
fn oversized_json_rpc_frame_is_drained_without_losing_the_next_message() {
    let mut frames = vec![b'x'; 2 * 1024 * 1024 + 8];
    frames
        .extend_from_slice(b"\n{\"jsonrpc\":\"2.0\",\"method\":\"ping\",\"id\":\"still-here\"}\n");
    let mut output = Vec::new();
    convo::agent::serve(
        std::io::Cursor::new(frames),
        &mut output,
        |_, _| unreachable!(),
    )
    .unwrap();
    let replies: Vec<Value> = String::from_utf8(output)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(replies.len(), 2);
    assert_eq!(replies[0]["error"]["code"], -32600);
    assert_eq!(
        replies[1],
        json!({"jsonrpc":"2.0","id":"still-here","result":{}})
    );
}

#[test]
fn repeated_appends_keep_the_windows_title_and_correlate_with_stream_lease() {
    use convo::{agent::call, runtime::Engine};
    let mut e = Engine::default();
    let title = "项目表单";
    let start = call(&mut e, "ui_begin", &json!({"title":title})).unwrap();
    call(&mut e, "ui_end", &json!({"streamId":start["streamId"]})).unwrap();
    let updated = call(
        &mut e,
        "ui_present",
        &json!({"mode":"append","ndjson":include_str!("../examples/tool-form.ndjson")}),
    )
    .unwrap();
    assert_eq!(updated["title"], title);
    assert_eq!(updated["nodeCount"], 3);
    assert!(call(&mut e, "ui_cancel", &json!({"streamId":start["streamId"]})).is_err());
}
