#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
#[cfg(windows)]
mod native;
#[cfg(windows)]
mod ui;

use convo::{
    agent,
    catalog::SCENES,
    cli,
    model::{Config, Provider},
    runtime::{Engine, Owner, Speed},
    stream::Origin,
};
use std::{path::PathBuf, time::Instant};

struct Options {
    desktop: bool,
    compact: bool,
    bar: bool,
    pin: bool,
    mcp: bool,
    headless: bool,
    scene: Option<usize>,
    speed: Speed,
    file: Option<PathBuf>,
    config: Option<Provider>,
    tools: Option<convo::tools::ToolConfig>,
    prompt: Option<String>,
    validate: bool,
    diagnostics: bool,
    templates: Option<PathBuf>,
    tool: Option<String>,
}

const HELP: &str = r#"Convo — Chat once. Reuse always
个人工作台（Convo） · 聊一次，反复用
Turn a conversation into a reusable tool. Start offline with Convo.exe --tool ledger.
Press F1 for help. See docs/MANUAL.md and docs/HELP.md in the release package.

--scene revenue|persona|tasks|subscribe|monitor|travel|meeting|blank
--speed slow|normal|fast|instant
--desktop (default)   --workspace   --compact   --bar   --no-pin
--file view.ndjson   [--validate]
--mcp   [--headless]
--mcp-config   Print the MCP client configuration for this executable
--model config.json   [--prompt "..."]
--list-clis
--cli codex|qwen|claude|gemini|ollama   [--cli-model ID]   [--prompt "..."]
--tools trusted-mcp-server.json
--templates DIRECTORY
--tool PLUGIN_ID   [--workspace]   [--templates DIRECTORY]
--list-tools   [--templates DIRECTORY]
--validate-plugin FILE.convo.json
--backup NEW_FILE.sqlite3
--export-csv TOOL_ID NEW_FILE.csv   [--source BUTTON_ID]
--version
--license   Print the GNU AGPL v3.0 text (AGPL-3.0-only)
--build-info
--diagnostics"#;

fn options() -> Result<Options, String> {
    let mut args = std::env::args().skip(1);
    let mut cli_name = None;
    let mut cli_model = None;
    let mut o = Options {
        desktop: true,
        compact: false,
        bar: false,
        pin: true,
        mcp: false,
        headless: false,
        scene: None,
        speed: Speed::Normal,
        file: None,
        config: None,
        tools: None,
        prompt: None,
        validate: false,
        diagnostics: false,
        templates: None,
        tool: None,
    };
    while let Some(flag) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{flag} 缺少参数"));
        match flag.as_str() {
            "--desktop" => o.desktop = true,
            "--workspace" => o.desktop = false,
            "--compact" => o.compact = true,
            "--bar" => o.bar = true,
            "--no-pin" => o.pin = false,
            "--mcp" => o.mcp = true,
            "--headless" => o.headless = true,
            "--model" => {
                o.config = Some(Provider::Api(
                    Config::load(&PathBuf::from(value()?))?.into(),
                ))
            }
            "--cli" => cli_name = Some(value()?),
            "--cli-model" => cli_model = Some(value()?),
            "--tools" => o.tools = Some(convo::tools::ToolConfig::load(&PathBuf::from(value()?))?),
            "--file" => o.file = Some(value()?.into()),
            "--validate" => o.validate = true,
            "--diagnostics" => o.diagnostics = true,
            "--templates" => o.templates = Some(value()?.into()),
            "--tool" => o.tool = Some(value()?),
            "--prompt" => o.prompt = Some(value()?),
            "--scene" => {
                let id = value()?;
                o.scene = Some(
                    SCENES
                        .iter()
                        .position(|scene| scene.id == id)
                        .ok_or("未知场景")?,
                )
            }
            "--speed" => {
                o.speed = match value()?.as_str() {
                    "slow" => Speed::Slow,
                    "normal" => Speed::Normal,
                    "fast" => Speed::Fast,
                    "instant" => Speed::Instant,
                    _ => return Err("未知播放速度".into()),
                }
            }
            "--help" | "-h" => {
                println!("{HELP}");
                std::process::exit(0)
            }
            _ if flag.to_ascii_lowercase().ends_with(".ndjson") => o.file = Some(flag.into()),
            _ => return Err(format!("未知参数 {flag}\n{HELP}")),
        }
    }
    if o.compact || o.bar {
        o.desktop = false;
    }
    if let Some(name) = cli_name {
        if o.config.is_some() || o.mcp || o.file.is_some() {
            return Err("请只选择一种输入源".into());
        }
        let program = cli::discover()
            .into_iter()
            .find(|program| program.kind.id().eq_ignore_ascii_case(&name))
            .ok_or("未找到指定 CLI，请用 --list-clis 检查本机安装")?;
        o.config = Some(Provider::Cli(cli::Config::new(
            program,
            cli_model.as_deref().unwrap_or_default(),
        )?));
    } else if cli_model.is_some() {
        return Err("--cli-model 需要 --cli".into());
    }
    if [o.mcp, o.config.is_some(), o.file.is_some()]
        .into_iter()
        .filter(|b| *b)
        .count()
        > 1
    {
        return Err("请只选择一种输入源".into());
    }
    if o.headless && !o.mcp {
        return Err("--headless 需要 --mcp".into());
    }
    if o.mcp && o.tools.is_some() {
        return Err("MCP 服务端由 Agent 负责工具调度，请勿同时指定 --tools".into());
    }
    if o.validate && o.file.is_none() {
        return Err("--validate 需要 --file".into());
    }
    if o.prompt.is_some() && o.config.is_none() {
        return Err("--prompt 需要 --model 或 --cli".into());
    }
    if o.tool.is_some() && (o.mcp || o.file.is_some() || o.scene.is_some() || o.prompt.is_some()) {
        return Err("--tool 不能与其他页面或初始指令同时使用".into());
    }
    Ok(o)
}

fn run() -> Result<(), String> {
    let started = Instant::now();
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|arg| arg == "--list-tools") {
        let dir = match args.len() {
            1 => convo::templates::default_directory(),
            3 if args[1] == "--templates" => PathBuf::from(&args[2]),
            _ => return Err("用法为 --list-tools [--templates DIRECTORY]".into()),
        };
        let mut library = convo::templates::Library::at(dir);
        let skipped = library.refresh_plugins();
        let tools: Vec<_> = library
            .plugins
            .all()
            .iter()
            .map(|plugin| {
                serde_json::json!({
                    "id":plugin.id,"name":plugin.name,"agentVisible":plugin.agent_visible,
                    "quickLabel":plugin.quick_label,"nodeCount":plugin.nodes().len()
                })
            })
            .collect();
        println!("{}", serde_json::json!({"tools":tools,"skipped":skipped}));
        return Ok(());
    }
    if args.len() == 2 && args[0] == "--backup" {
        convo::storage::backup(std::path::Path::new(&args[1]))?;
        println!("{}", serde_json::json!({"backup":"ok","verified":true}));
        return Ok(());
    }
    if args.first().is_some_and(|arg| arg == "--export-csv") {
        let source = match args.len() {
            3 => None,
            5 if args[3] == "--source" => Some(args[4].to_str().ok_or("保存按钮 ID 无效")?),
            _ => {
                return Err("用法为 --export-csv TOOL_ID NEW_FILE.csv [--source BUTTON_ID]".into());
            }
        };
        let rows = convo::storage::export_tool_csv(
            args[1].to_str().ok_or("工具 ID 无效")?,
            source,
            std::path::Path::new(&args[2]),
        )?;
        println!("{}", serde_json::json!({"export":"csv","rows":rows}));
        return Ok(());
    }
    if args.len() == 1 && args[0] == "--license" {
        print!("{}", include_str!("../LICENSE"));
        return Ok(());
    }
    if args.len() == 1 && args[0] == "--version" {
        println!("Convo {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if args.len() == 1 && args[0] == "--build-info" {
        println!(
            "{}",
            serde_json::json!({
                "product":"Convo",
                "license":env!("CARGO_PKG_LICENSE"),
                "version":env!("CARGO_PKG_VERSION"),
                "target":env!("CONVO_TARGET"),
                "sourceFingerprint":env!("CONVO_FINGERPRINT"),
            })
        );
        return Ok(());
    }
    if args.len() == 2 && args[0] == "--validate-plugin" {
        let pack = convo::templates::Pack::read(std::path::Path::new(&args[1]))?;
        println!(
            "{}",
            serde_json::json!({"templates":pack.templates.iter().map(|t| &t.id).collect::<Vec<_>>()})
        );
        return Ok(());
    }
    if args.len() == 1 && args[0] == "--list-clis" {
        println!("{}", serde_json::json!(cli::discover()));
        return Ok(());
    }
    if args.len() == 1 && args[0] == "--mcp-config" {
        println!("{}", agent::client_config()?);
        return Ok(());
    }
    let opts = options()?;
    let mut engine = Engine::default();
    let mut library = convo::templates::Library::at(
        opts.templates
            .clone()
            .unwrap_or_else(convo::templates::default_directory),
    );
    library.refresh_plugins();
    if let Some(name) = &opts.tool
        && library.plugins.by_name(name).is_none()
    {
        return Err("未找到本机工具，请用 --list-tools 查看可用标识".into());
    }
    engine.stream.plugins = library.plugins;
    engine.speed = opts.speed;
    if let Some(cfg) = &opts.tools {
        engine.allowed_tools = cfg.allowed_tools.clone();
    }
    if opts.mcp {
        engine.owner = Owner::Mcp;
        engine.title = "MCP".into();
        if opts.headless {
            return agent::serve(
                std::io::stdin().lock(),
                std::io::stdout().lock(),
                |name, args| agent::call(&mut engine, name, args),
            )
            .map_err(|e| e.to_string());
        }
    } else if let Some(path) = &opts.file {
        let metadata = path.metadata().map_err(|_| "无法读取 NDJSON 文件")?;
        if !metadata.is_file() || metadata.len() > 16 * 1024 * 1024 {
            return Err("请选择不超过 16 MiB 的 NDJSON 文件".into());
        }
        let data = std::fs::read(path).map_err(|_| "无法读取 NDJSON 文件")?;
        if opts.validate {
            engine.stream.push(&data, Origin::Editor);
            engine.stream.finish(Origin::Editor);
            let issues = engine.stream.forest.issues();
            let valid = engine.stream.trace.errors == 0 && issues.is_empty();
            engine.state = if valid {
                convo::runtime::State::Done
            } else {
                convo::runtime::State::Failed
            };
            let mut report = engine.snapshot(false);
            report["issues"] = serde_json::json!(issues);
            println!("{report}");
            for line in &engine.stream.trace.lines {
                if let Some(error) = &line.error {
                    eprintln!("Line {}: {error}", line.number);
                }
            }
            for issue in issues {
                eprintln!("{} · {} · {}", issue.node_id, issue.code, issue.message);
            }
            if !valid {
                std::process::exit(1);
            }
            return Ok(());
        }
        engine.play_custom(
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            String::from_utf8(data).map_err(|_| "请选择 UTF-8 编码的文件")?,
        );
    } else if let Some(config) = &opts.config {
        engine.owner = Owner::Model;
        engine.title = config.title();
    } else if let Some(scene) = opts.scene {
        engine.play_scene(scene);
    } else {
        engine.title = "本机工具".into();
    }
    #[cfg(windows)]
    {
        ui::launch(opts, engine, started);
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = started;
        Err("The native desktop host requires Windows. Use --mcp --headless or --file ... --validate.".into())
    }
}

fn main() {
    if let Err(e) = run() {
        eprintln!("Convo: {e}");
        #[cfg(windows)]
        if std::env::args().len() == 1 {
            native::error_dialog(&e);
        }
        std::process::exit(2)
    }
}
