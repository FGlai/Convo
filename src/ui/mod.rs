//! GPUI host. All UI state mutations run on the event thread; producers deliver
//! bytes through bounded channels. No repaint loop runs while the surface is idle.
use crate::{
    Options,
    native::{self, Hotkey, Shell},
};
use convo::{
    agent,
    catalog::{CATALOG, SCENES},
    cli,
    model::{self, Config, Provider},
    protocol::{Kind, Node, pretty_value},
    runtime::{Engine, Notice, Owner, Speed, State},
    storage,
    stream::Origin,
    weather,
};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::{
    component::{
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        theme::{Theme, ThemeMode},
    },
    prelude::*,
    *,
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

mod background;
mod calendar;
mod cards;
mod chart;
mod chrome;
mod components;
mod connection;
mod conversation;
mod desktop;
mod diagnostics;
mod editor;
mod help;
mod history;
mod inspector;
mod layers;
mod style;
mod toolbox;
use style::*;

const LOCAL_HINT: &str = "输入「打开工具 账本」或「使用模板 作业登记」";

pub fn launch(options: Options, engine: Engine, started: Instant) {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            gpui_kit::component::set_locale("zh-CN");
            Theme::change(ThemeMode::Light, None, cx);
            Theme::update(cx, |theme| {
                theme.font_family = FONT.into();
                theme.font_size = px(15.);
                theme.radius = px(8.);
                theme.primary = rgb(BLUE).into();
                theme.border = rgb(LINE).into();
                theme.input = rgb(0xd7dfeb).into();
                theme.ring = rgb(BLUE).into();
                // Leave the application base transparent for the DWM backdrop.
                theme.background = transparent_black();
            });
            let screen = cx
                .primary_display()
                .map(|d| d.visible_bounds().size)
                .unwrap_or(size(px(1440.), px(900.)));
            let dim = size(
                (screen.width - px(48.)).min(px(1350.)),
                (screen.height - px(48.)).min(px(880.)),
            );
            let opts = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, dim, cx))),
                window_min_size: Some(size(px(436.), px(500.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Convo · 个人对话工作台".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                window_background: if options.desktop {
                    WindowBackgroundAppearance::Transparent
                } else {
                    WindowBackgroundAppearance::Blurred
                },
                focus: !options.mcp && !options.desktop,
                ..Default::default()
            };
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit()
                }
            })
            .detach();
            let mcp = options.mcp;
            let opening = gpui_kit::open_window(opts, cx, move |win, cx| {
                cx.new(|cx| View::new(options, engine, started, win, cx))
            });
            cx.spawn(async move |cx| {
                if let Err(err) = opening.await {
                    let message =
                        format!("无法初始化图形窗口。请检查显卡驱动和 Direct3D 11 支持。\n{err}");
                    eprintln!("{message}");
                    if !mcp {
                        native::error_dialog(&message);
                    }
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });
}

#[derive(Clone, Copy, PartialEq)]
enum Inspect {
    Text,
    Raw,
    Data,
    Request,
}

#[derive(Clone)]
enum Cmd {
    Help(help::Topic),
    OpenManual,
    NewConversation,
    SelectTab(usize),
    CloseTab(usize),
    ReopenTab,
    TabList,
    ShiftTab(bool),
    Desktop,
    Pin,
    Pass,
    Compact,
    Bar,
    Watch,
    Minimize,
    Maximize,
    Close,
    Scene(usize),
    Scenes,
    Tools,
    OpenTool(String),
    Replay,
    SetSpeed(Speed),
    Speed,
    Pause,
    Stop,
    Faults,
    Inspector,
    ShowConversation,
    Inspect(Inspect),
    Copy,
    CopyMcp,
    CopyProgramPath,
    Backup,
    Export,
    Follow,
    Settings,
    Action(String),
    Confirm,
    Dismiss,
    Toggle(String),
    Check(String, usize),
    Select(String),
    SelectOption {
        id: String,
        path: String,
        value: String,
    },
    KeepSelection,
    ChooseDate(String),
    ApplyDate(bool),
    ExpandText(String),
    SubmitPrompt,
    RepairResponse,
    UndoPageEdit,
    AttachOutline,
    DraftRedesign,
    AttachForm,
    Add,
    Template(usize),
    Paste,
    Parent,
    SetParent(Option<String>),
    Insert,
    SaveTemplate,
    SavePagePlugin,
    SharePlugin,
    CancelSave,
    DismissNotice,
    Connection,
    SourceTab(connection::Tab),
    ChooseDeepSeek,
    ChooseCli(cli::Kind),
    ScanCli,
    ApplyConnection(bool),
    Visibility,
    CanvasWidth,
    History,
    HistoryPage(usize),
    HistoryOptions,
    HistoryMode(Option<history::Mode>),
    HistoryStack,
    TogglePanel(String),
    RestorePanel(String),
    AppendPanel(String),
    DeletePanel(String),
    MoveCard(String, i32),
    FloatCard(String),
    DockCards,
    HideCard(String),
    ShowHiddenCards,
    FoldCard(String, Option<storage::CardFold>),
    FoldCards(Option<storage::CardFold>),
    FoldMenu,
    CardMenu(String),
    DeleteCard(String),
    Workbench,
    Board(history::Tab),
    QuickMenu,
    PanelMenu(String),
    ConfirmPanelDelete(String),
    PinPanel(String, bool),
    MoveShortcut(String, bool),
    GroupMenu(String),
    GroupName(String),
    EditPanelName(String),
    RenamePanel(String, String),
    EditGroupName(String),
    DissolveGroup(String),
    Regroup(String, String),
    Browse(usize),
    SetGroup(String, String),
    FilterMenu,
    FilterGroup(Option<String>),
    SaveEdit,
    GenerateAppend,
    Background,
    ChooseImage,
    SetBackground(background::Style),
    SaveRecord,
    SearchRecords,
    ClearRecordSearch,
    UpdateRecord,
    ExportRecords,
    DeleteRecord,
    RecordPage(usize),
    ReadRecord(i64),
    FillRecord(i64),
}
type MenuItems = Vec<(String, String, Cmd, bool)>;
struct Menu {
    at: Point<Pixels>,
    prefer_above: bool,
    items: MenuItems,
    scroll: ScrollHandle,
    selected: usize,
}
#[derive(Clone)]
enum Control {
    Single(Entity<InputState>),
    Multi(Entity<TextareaState>),
}

struct EditBackup {
    content: String,
    layout: storage::CanvasLayout,
    dialog: model::Dialog,
    after: u64,
}

struct View {
    tabs: history::Tabs,
    edit_backup: Option<EditBackup>,
    engine: Engine,
    shell: Shell,
    desktop: desktop::Layout,
    inputs: HashMap<String, Control>,
    required: std::collections::HashSet<String>,
    expanded_text: std::collections::HashSet<String>,
    calendar: Option<calendar::Editor>,
    prompt: Entity<InputState>,
    focus: FocusHandle,
    modal_focus: FocusHandle,
    help: Option<help::Topic>,
    help_scroll: ScrollHandle,
    editor: Option<editor::Builder>,
    library: convo::templates::Library,
    menu: Option<Menu>,
    toast: Option<Notice>,
    toast_seq: u64,
    inspector: Inspect,
    follow: bool,
    log_open: bool,
    log_only: bool,
    stage_scroll: ScrollHandle,
    log_scroll: ScrollHandle,
    raw_log: inspector::LogView,
    last_frame: Instant,
    scheduled: bool,
    started: Instant,
    first_draw: Option<u128>,
    diagnostics: Option<diagnostics::Diagnostics>,
    revision: u64,
    last_log: u64,
    config: Option<Provider>,
    cli_session: Option<cli::Session>,
    weather: Option<weather::Query>,
    conversation: conversation::Conversation,
    sources: connection::Sources,
    tools: Option<convo::tools::ToolConfig>,
    dialog: model::Dialog,
    connection: Option<connection::ConnectionForm>,
    cancel_model: Option<async_channel::Sender<()>>,
    selected_mark: Option<(String, usize)>,
    file_text: Option<String>,
    readout: String,
    history: history::History,
    background: background::Background,
}

impl View {
    fn new(
        options: Options,
        engine: Engine,
        started: Instant,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (mut shell, keys) = Shell::new(win, options.pin);
        if options.desktop && !shell.toggle_desktop(win, cx) {
            win.set_background_appearance(WindowBackgroundAppearance::Blurred);
            eprintln!("无法创建透明桌面画布，已打开工作台");
        }
        if options.diagnostics {
            eprintln!(
                "{}",
                json!({"event":"hotkeys","pass":shell.can_pass,"toggle":shell.can_toggle})
            );
        }
        let focus = cx.focus_handle();
        win.focus(&focus, cx);
        let placeholder = match engine.owner {
            Owner::Mcp => "输入给 Agent 的指令…",
            Owner::Model => "提问或描述你需要的界面…",
            Owner::Demo => LOCAL_HINT,
        };
        let prompt = cx.new(|cx| InputState::new(win, cx).placeholder(placeholder));
        if shell.desktop.is_some() {
            win.focus(&prompt.focus_handle(cx), cx);
        }
        cx.observe_window_activation(win, |view, win, cx| {
            if !win.is_window_active() && view.shell.desktop.is_some() {
                view.desktop.drag = None;
                view.end_card_drag(win, cx);
                if view.menu.take().is_some() {
                    cx.notify();
                }
            }
        })
        .detach();
        cx.subscribe_in(&prompt, win, |this, _, e: &InputEvent, win, cx| {
            if matches!(e, InputEvent::PressEnter { .. })
                && this.menu.is_none()
                && !this.modal_open()
            {
                this.go(Cmd::SubmitPrompt, point(px(0.), px(0.)), win, cx);
            }
        })
        .detach();

        cx.spawn_in(win, async move |view, cx| {
            while let Ok(key) = keys.recv().await {
                if view
                    .update_in(cx, |view, win, cx| {
                        match key {
                            Hotkey::Toggle => view.shell.toggle_visibility(),
                            Hotkey::PassThrough => view.pass(win, cx),
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        if options.mcp {
            let (port, rx) = async_channel::bounded::<agent::Command>(8);
            agent::start(port);
            cx.spawn_in(win, async move |view, cx| {
                while let Ok(command) = rx.recv().await {
                    if view
                        .update_in(cx, |view, win, cx| {
                            let update = matches!(
                                command.name.as_str(),
                                "ui_begin" | "ui_push" | "ui_end" | "ui_present" | "ui_cancel"
                            );
                            if update && view.engine.external_id().is_some() {
                                let now = Instant::now();
                                view.engine.advance(now - view.last_frame);
                                view.last_frame = now;
                            }
                            let lines = view.engine.stream.trace.received;
                            let revision = view.engine.revision;
                            let result =
                                agent::call(&mut view.engine, &command.name, &command.args);
                            if update && result.is_ok() {
                                if matches!(command.name.as_str(), "ui_begin" | "ui_present") {
                                    let replaced = revision != view.engine.revision;
                                    view.conversation
                                        .agent_started(replaced, if replaced { 0 } else { lines });
                                }
                                view.after_change(win, cx);
                                if command.name == "ui_begin" {
                                    view.last_frame = Instant::now();
                                }
                            }
                            let _ = command.reply.send(result);
                        })
                        .is_err()
                    {
                        return;
                    }
                }
                let _ = view.update_in(cx, |_, win, _| win.remove_window());
            })
            .detach();
        }
        let file_text = options
            .file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok());
        let revision = engine.revision;
        let readout = String::new();
        let show_summary = options.desktop || engine.owner != Owner::Demo;
        let mut this = Self {
            tabs: history::Tabs::default(),
            edit_backup: None,
            engine,
            shell,
            desktop: desktop::Layout::default(),
            inputs: HashMap::new(),
            required: Default::default(),
            expanded_text: Default::default(),
            calendar: None,
            prompt,
            focus,
            modal_focus: cx.focus_handle(),
            help: None,
            help_scroll: ScrollHandle::new(),
            editor: None,
            library: convo::templates::Library::at(
                options
                    .templates
                    .unwrap_or_else(convo::templates::default_directory),
            ),
            menu: None,
            toast: None,
            toast_seq: 0,
            inspector: if show_summary {
                Inspect::Text
            } else {
                Inspect::Raw
            },
            follow: true,
            log_open: true,
            log_only: false,
            stage_scroll: ScrollHandle::new(),
            log_scroll: ScrollHandle::new(),
            raw_log: inspector::LogView::new(cx),
            last_frame: Instant::now(),
            scheduled: false,
            started,
            first_draw: None,
            diagnostics: options.diagnostics.then(diagnostics::Diagnostics::default),
            revision,
            last_log: 0,
            config: options.config,
            cli_session: None,
            weather: None,
            conversation: conversation::Conversation::default(),
            sources: connection::Sources::default(),
            tools: options.tools,
            dialog: model::Dialog::default(),
            connection: None,
            cancel_model: None,
            selected_mark: None,
            file_text,
            readout,
            history: history::History::default(),
            background: background::Background::default(),
        };
        this.library.plugins = this.engine.stream.plugins.clone();
        this.start_history(win, cx);
        if options.compact || options.bar {
            let bar = options.bar;
            let view = cx.weak_entity();
            win.on_next_frame(move |win, cx| {
                let _ = view.update(cx, |view, cx| {
                    view.shell.toggle_compact(win, cx);
                    if bar {
                        view.shell.toggle_bar(win, cx);
                    }
                    cx.notify();
                });
            });
        }
        if !options.mcp {
            this.scan_cli(win, cx);
        }
        if let Some(tool) = options.tool {
            this.open_tool(&tool, win, cx);
        } else if let Some(prompt) = options.prompt {
            if prompt.starts_with("使用模板") || prompt.starts_with("打开工具") {
                if let Err(message) = this.try_template(&prompt, win, cx) {
                    this.engine.report(message, false);
                }
                this.after_change(win, cx);
            } else if let Some(query) = weather::Query::parse(&prompt) {
                this.run_weather(query, model::Input::Prompt(prompt), win, cx);
            } else {
                this.run_model(model::Input::Prompt(prompt), win, cx);
            }
        } else {
            this.prepare_cli();
        }
        this
    }

    fn modal_open(&self) -> bool {
        self.help.is_some()
            || self.engine.confirmation.is_some()
            || self.editor.is_some()
            || self.calendar.is_some()
            || self.connection.is_some()
            || self.editing_history()
    }
    fn narrow(win: &Window) -> bool {
        win.viewport_size().width < px(980.)
    }
    fn log_visible(&self, win: &Window) -> bool {
        if self.shell.desktop.is_some() {
            self.desktop.inspector
        } else if Self::narrow(win) {
            self.log_only
        } else {
            self.log_open
        }
    }

    fn command(&self, el: Stateful<Div>, cmd: Cmd, cx: &Context<Self>) -> Stateful<Div> {
        el.on_click(cx.listener(move |this, e: &ClickEvent, win, cx| {
            cx.stop_propagation();
            this.go(cmd.clone(), e.position(), win, cx)
        }))
    }

    fn pass(&mut self, win: &mut Window, cx: &mut Context<Self>) {
        match self.shell.toggle_pass() {
            Ok(s) => self.toast(s, true, win, cx),
            Err(e) => self.toast(e, false, win, cx),
        }
    }

    fn toast(
        &mut self,
        message: impl Into<String>,
        ok: bool,
        win: &Window,
        cx: &mut Context<Self>,
    ) {
        self.toast_seq += 1;
        let seq = self.toast_seq;
        self.toast = Some(Notice {
            text: message.into(),
            ok,
        });
        cx.spawn_in(win, async move |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(3300))
                .await;
            let _ = view.update_in(cx, |view, _, cx| {
                if view.toast_seq == seq {
                    view.toast = None;
                    cx.notify()
                }
            });
        })
        .detach();
    }

    fn supports_summary(&self) -> bool {
        self.engine.owner != Owner::Demo || self.weather.is_some() || self.conversation.active
    }

    fn has_local_form(&self) -> bool {
        self.engine.stream.forest.iter().any(|node| {
            node.kind == Kind::Button && node.text("actionId") == convo::actions::SAVE_LOCAL_FORM
        })
    }

    fn after_change(&mut self, win: &mut Window, cx: &mut Context<Self>) {
        self.update_history(win, cx);
        self.conversation.update(&self.engine, self.follow);
        if self.revision != self.engine.revision {
            self.edit_backup = None;
            self.revision = self.engine.revision;
            self.inputs.clear();
            self.calendar = None;
            self.required.clear();
            self.expanded_text.clear();
            self.menu = None;
            self.editor = None;
            self.toast = None;
            if self.engine.owner != Owner::Model {
                self.dialog.clear();
            }
            if self.shell.desktop.is_none() {
                self.inspector = if self.supports_summary() {
                    Inspect::Text
                } else if self.has_local_form() {
                    Inspect::Data
                } else {
                    Inspect::Raw
                };
            }
            self.follow = true;
            self.log_only = false;
            self.selected_mark = None;
            self.stage_scroll.set_offset(Point::default());
            self.last_log = 0;
            self.raw_log.clear();
            self.readout.clear();
        }
        if let Some(note) = self.engine.notice.take() {
            // A second floating notice would obscure the same result and
            // the repair button at the bottom of the open conversation.
            let visible = self.inspector == Inspect::Text
                && self.log_visible(win)
                && !self.desktop.collapsed
                && self.follow
                && self.conversation.shows_notice(&note.text);
            if !visible {
                self.toast(note.text, note.ok, win, cx);
            }
        }
        if self.engine.stream.trace.received != self.last_log {
            self.last_log = self.engine.stream.trace.received;
            let stream = &self.engine.stream;
            self.required = convo::actions::required_bindings(&stream.forest);
            // Retire controls when a same-id update changes its binding/type.
            // The model still owns the draft if that path returns later.
            self.inputs.retain(|key, _| {
                let mut parts = key.splitn(3, '\n');
                let Some(node) = parts.next().and_then(|id| stream.forest.nodes.get(id)) else {
                    return false;
                };
                node.kind == Kind::Field
                    && node.bind().as_deref() == parts.next()
                    && parts.next() == Some(node.text("inputType"))
            });
            if stream.trace.lines.back().is_some_and(|l| {
                matches!(l.origin, Origin::Action | Origin::Editor | Origin::Fault)
            }) && let Some(mut root) = stream.last_id.as_deref()
            {
                while let Some(parent) = stream
                    .forest
                    .nodes
                    .get(root)
                    .and_then(|n| n.parent_id.as_deref())
                {
                    root = parent;
                }
                if stream
                    .forest
                    .nodes
                    .get(root)
                    .is_some_and(|n| !n.text("templateSource").is_empty())
                    && stream
                        .trace
                        .lines
                        .back()
                        .is_some_and(|l| l.origin == Origin::Editor)
                {
                    let index = stream
                        .forest
                        .roots()
                        .iter()
                        .take_while(|id| id.as_str() != root)
                        .count();
                    self.reveal_root(index);
                } else if stream.forest.roots().last().is_some_and(|id| id == root) {
                    self.stage_scroll.scroll_to_bottom();
                }
            }
        }
        cx.notify();
    }

    fn reveal_root(&self, index: usize) {
        let above = self
            .engine
            .stream
            .forest
            .roots()
            .iter()
            .take(index)
            .filter(|id| self.in_flow(id))
            .count();
        let header = self.shell.desktop.is_none() && !self.history.layout.hidden.is_empty();
        self.stage_scroll
            .scroll_to_top_of_item(above + usize::from(header));
    }

    fn sync_plugins(&mut self) {
        // A warm CLI has an immutable system prompt. Restart it lazily if the
        // public catalog changed, retaining the bounded conversation.
        if self.cli_session.is_some()
            && self.engine.stream.plugins.manifest() != self.library.plugins.manifest()
        {
            self.cli_session = None;
        }
        self.engine.stream.plugins = self.library.plugins.clone();
    }

    fn stop(&mut self) {
        if let Some(cancel) = self.cancel_model.take() {
            cancel.close();
        }
        if self.engine.has_replacement() {
            self.cli_session = None;
        }
        self.engine.interrupt();
        self.conversation.update(&self.engine, self.follow);
    }

    fn run_weather(
        &mut self,
        mut query: weather::Query,
        input: model::Input,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let request = match &input {
            model::Input::Prompt(_) => None,
            model::Input::Action(action) => Some(action.request_id),
        };
        let continuing =
            self.weather.is_some() && self.engine.stream.forest.nodes.contains_key("weather-card");
        if request.is_none() && !continuing {
            self.update_history(win, cx);
            self.conversation.clear();
            self.dialog.clear();
            self.cli_session = None;
        }
        if continuing
            && request.is_none()
            && query.city.is_empty()
            && let Some(previous) = &self.weather
        {
            query.city.clone_from(&previous.city);
        }
        let title = if query.city.is_empty() {
            "天气助手"
        } else {
            "Open-Meteo"
        };
        match self.engine.begin_external(
            self.engine.owner,
            title,
            request.is_none() && !continuing,
            request,
        ) {
            Ok(id) => {
                if continuing
                    && request.is_none()
                    && !query.city.is_empty()
                    && self.engine.stream.forest.nodes.contains_key("city-field")
                {
                    self.engine
                        .stream
                        .model
                        .set("/name", query.city.clone().into());
                }
                self.weather = Some(query.clone());
                self.receive(
                    id,
                    weather::connect(query, request.is_some()),
                    Some(input),
                    win,
                    cx,
                );
            }
            Err(message) => self.engine.report(message, false),
        }
    }

    fn prepare_cli(&mut self) {
        self.cli_session = match &self.config {
            Some(Provider::Cli(config)) => cli::Session::prepare(
                config,
                &self.engine.allowed_tools,
                &self.engine.stream.plugins,
            ),
            _ => None,
        };
    }

    fn can_repair_response(&self) -> bool {
        self.can_continue_model()
            && self.engine.state == State::Done
            && self.engine.response_error.is_some()
            && self.engine.turn_errors() > 0
            && !self.engine.has_replacement()
            && self.engine.confirmation.is_none()
    }

    fn can_undo_page_edit(&self) -> bool {
        !self.engine.can_stop()
            && self.can_continue_model()
            && self
                .edit_backup
                .as_ref()
                .is_some_and(|backup| backup.after == self.engine.stream.trace.received)
    }

    fn undo_page_edit(&mut self) {
        if !self.can_undo_page_edit() {
            return;
        }
        let Some(backup) = self.edit_backup.take() else {
            return;
        };
        match convo::stream::Stream::from_snapshot(
            &backup.content,
            self.engine.stream.model.clone(),
        ) {
            Ok(mut stream) => {
                stream.plugins = self.engine.stream.plugins.clone();
                self.engine.stream = stream;
                self.engine
                    .reconnect(Owner::Model, self.engine.title.clone());
                self.dialog = backup.dialog;
                self.cli_session = None;
                self.history.layout = backup.layout;
                self.history.dirty();
                self.last_log = 0;
                self.inputs.clear();
                self.raw_log.clear();
                self.conversation.undone();
            }
            Err(reason) => self.engine.report(reason, false),
        }
    }

    fn run_model(&mut self, input: model::Input, win: &mut Window, cx: &mut Context<Self>) {
        self.generate(input, false, win, cx)
    }

    fn generate(
        &mut self,
        input: model::Input,
        append: bool,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(config) = self.config.clone() else {
            return;
        };
        let req = match &input {
            model::Input::Action(r) => Some(r.request_id),
            _ => None,
        };
        let replace = req.is_none() && !append && !self.can_continue_model();
        let edit = match &input {
            model::Input::Prompt(prompt)
                if !append && !replace && !self.engine.stream.forest.nodes.is_empty() =>
            {
                model::PageEdit::from_prompt(prompt)
            }
            _ => model::PageEdit::Continue,
        };
        if edit == model::PageEdit::Clear {
            self.update_history(win, cx);
            self.dialog.clear();
            self.prepare_cli();
            self.engine.clear_for_model(&config.title());
            if let model::Input::Prompt(prompt) = &input {
                self.conversation.cleared(prompt);
            }
            self.inspector = Inspect::Text;
            self.engine
                .report("已清空画布，原页面和数据保留在历史中", true);
            return;
        }
        if replace {
            self.update_history(win, cx);
            self.conversation.clear();
            self.dialog.clear();
            self.cli_session = None;
        }
        self.weather = None;
        let result = if append {
            self.engine.begin_append()
        } else if edit == model::PageEdit::Redesign {
            self.update_history(win, cx);
            self.engine.begin_redesign()
        } else {
            let title = if replace {
                config.title()
            } else {
                String::new()
            };
            self.engine
                .begin_external(Owner::Model, &title, replace, req)
        };
        let id = match result {
            Ok(id) => id,
            Err(e) => {
                self.engine.report(e, false);
                return;
            }
        };
        if !replace && req.is_none() && edit != model::PageEdit::Redesign {
            self.bind_tool_provider();
        }
        if self.cli_session.is_none() {
            self.prepare_cli();
        }
        let mut dialog = if append && matches!(config, Provider::Api(_)) {
            model::Dialog::default()
        } else {
            self.dialog.clone()
        };
        dialog.include_form &= self.can_attach_form() && req.is_none();
        dialog.include_outline &= self.can_attach_outline() && req.is_none();
        if edit == model::PageEdit::Redesign {
            dialog.attach_redesign(&self.engine.stream);
            self.raw_log.clear();
        } else {
            dialog.attach_plugins(&self.engine.stream, append);
            if !append
                && !replace
                && let model::Input::Prompt(prompt) = &input
                && !self.engine.stream.forest.nodes.is_empty()
            {
                let scope = dialog.page_edits(&self.engine.stream, prompt);
                self.engine.enable_page_edits(scope);
            }
        }
        let connection = match &self.cli_session {
            Some(session) => session.send(input.clone(), dialog),
            None => config.connect(input.clone(), dialog, self.engine.allowed_tools.clone()),
        };
        self.receive(id, connection, Some(input), win, cx);
    }

    fn receive(
        &mut self,
        id: u64,
        connection: model::Connection,
        input: Option<model::Input>,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toast = None;
        self.cancel_model = Some(connection.cancel_handle());
        self.last_frame = Instant::now();
        let record = input.is_some() && self.weather.is_none();
        let redesign = self.engine.has_replacement();
        let mut backup = (record
            && !redesign
            && matches!(input, Some(model::Input::Prompt(_)))
            && !self.engine.stream.forest.roots().is_empty())
        .then(|| EditBackup {
            content: self.engine.stream.forest.snapshot(),
            layout: self.history.layout.clone(),
            dialog: self.dialog.clone(),
            after: self.engine.stream.trace.received,
        });
        let previous_roots = self.engine.stream.forest.roots().len();
        let mut reveal_addition =
            !redesign && previous_roots > 0 && matches!(input, Some(model::Input::Prompt(_)));
        let request = match &input {
            Some(model::Input::Prompt(prompt)) => prompt.clone(),
            Some(model::Input::Action(_)) if let Some(query) = &self.weather => query.title(),
            Some(model::Input::Action(request)) => self
                .engine
                .stream
                .forest
                .nodes
                .get(&request.node_id)
                .map(|node| node.label("label"))
                .filter(|label| !label.is_empty())
                .unwrap_or_else(|| "提交表单".into()),
            None => "调用已确认的工具".into(),
        };
        if matches!(input, Some(model::Input::Prompt(_)))
            && self.engine.owner == Owner::Model
            && self.shell.desktop.is_some()
            && desktop::width(win) >= 870.
            && !self.desktop.keep_inspector_closed
        {
            self.desktop.inspector = true;
        }
        if self.inspector != Inspect::Raw
            && (!self.conversation.active || matches!(input, Some(model::Input::Prompt(_))))
        {
            self.inspector = Inspect::Text;
        }
        self.follow = true;
        self.conversation.begin(
            &request,
            if redesign {
                "正在重新设计，校验后切换"
            } else {
                "已接收指令"
            },
            self.engine.response_stream().trace.received,
        );
        cx.spawn_in(win, async move |view, context| {
            loop {
                context
                    .background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                let ticking = view.update(context, |view, context| {
                    if view.engine.external_id() != Some(id) {
                        return false;
                    }
                    if !view.desktop.collapsed {
                        context.notify();
                    }
                    true
                });
                if !matches!(ticking, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
        cx.spawn_in(win, async move |view, cx| {
            let mut transcript = Vec::new();
            while let Ok(output) = connection.events.recv().await {
                let keep = view.update_in(cx, |view, win, cx| {
                    if view.engine.external_id() != Some(id) {
                        return false;
                    }
                    let now = Instant::now();
                    view.engine.advance(now - view.last_frame);
                    view.last_frame = now;
                    let end = match output {
                        model::Output::Status(status) => {
                            view.conversation.status(status);
                            false
                        }
                        model::Output::Chunk(bytes) => {
                            if record && transcript.len() <= model::Dialog::LIMIT {
                                transcript.extend_from_slice(
                                    &bytes[..bytes
                                        .len()
                                        .min(model::Dialog::LIMIT + 1 - transcript.len())],
                                );
                            }
                            let _ = view.engine.external_chunk(id, &bytes);
                            false
                        }
                        model::Output::End(result) => {
                            let message = result.as_ref().err().cloned().unwrap_or_default();
                            let _ = view.engine.end_external(id, result.is_ok(), &message);
                            if view.engine.stream.edit_summary().is_some()
                                && let Some(mut snapshot) = backup.take()
                                && !view.engine.stream.trace.lines.iter().any(|line| {
                                    line.number > snapshot.after && line.origin == Origin::Editor
                                })
                            {
                                snapshot.after = view.engine.stream.trace.received;
                                view.edit_backup = Some(snapshot);
                                view.history.clean_layout(&view.engine.stream);
                            }
                            if redesign {
                                // A warm session may retain superseded or rejected nodes.
                                view.cli_session = None;
                                if view.engine.state == State::Done {
                                    view.dialog.clear();
                                } else if result.is_ok() {
                                    view.dialog
                                        .remember_failed_redesign(view.engine.response_stream());
                                }
                            }
                            if record
                                && result.is_ok()
                                && !view.engine.has_replacement()
                                && let Some(turn) = &input
                            {
                                let errors = view.engine.turn_errors();
                                view.dialog.remember_edits(&view.engine.stream, errors);
                                if errors != 0 {
                                    // A live provider thread would still see the rejected definitions.
                                    view.cli_session = None;
                                }
                                if let Some(mapped) = view
                                    .engine
                                    .stream
                                    .take_append_transcript()
                                    .or_else(|| view.engine.stream.corrected_transcript())
                                {
                                    view.dialog.record(turn, mapped.as_bytes());
                                    // Reopen with the accepted IDs and definitions only.
                                    view.cli_session = None;
                                } else {
                                    view.dialog.record(turn, &transcript);
                                }
                            }
                            // A failed prompt can be corrected and resubmitted.
                            // Never replay a side-effecting action, steal focus,
                            // or overwrite what the operator has typed meanwhile.
                            if view.engine.state == State::Failed
                                && let Some(model::Input::Prompt(prompt)) = &input
                                && view.prompt.read(cx).value().is_empty()
                            {
                                view.prompt
                                    .update(cx, |s, cx| s.set_value(prompt.clone(), win, cx));
                            }
                            view.cancel_model = None;
                            true
                        }
                    };
                    view.after_change(win, cx);
                    if reveal_addition && view.engine.stream.forest.roots().len() > previous_roots {
                        view.reveal_root(previous_roots);
                        reveal_addition = false;
                    }
                    !end
                });
                if !matches!(keep, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn dispatch_action(&mut self, win: &mut Window, cx: &mut Context<Self>) {
        if let Some(request) = self.engine.busy.clone()
            && request.action_id == convo::actions::SAVE_LOCAL_FORM
        {
            self.save_form_submission(&request, win, cx);
            return;
        }
        self.record_submission(win, cx);
        if self.engine.confirmation.is_some() {
            win.focus(&self.modal_focus, cx);
        } else if let Some(req) = self.engine.busy.clone() {
            if self.engine.owner == Owner::Mcp {
                let label = self
                    .engine
                    .stream
                    .forest
                    .nodes
                    .get(&req.node_id)
                    .map(|node| node.text("label"))
                    .unwrap_or("提交表单");
                self.conversation.begin(
                    label,
                    "等待 Agent 响应",
                    self.engine.stream.trace.received,
                );
            } else if req.action_id == "stats_weather" {
                self.run_weather(
                    weather::Query::submitted(&req),
                    model::Input::Action(req),
                    win,
                    cx,
                );
            } else if req.action_id.starts_with("mcp:")
                && let Some(tools) = self.tools.clone()
            {
                match self
                    .engine
                    .begin_external(self.engine.owner, "", false, Some(req.request_id))
                {
                    Ok(id) => self.receive(id, convo::tools::connect(tools, req), None, win, cx),
                    Err(e) => {
                        self.stop();
                        self.engine.report(e, false);
                    }
                }
            } else if self.engine.owner == Owner::Model {
                self.run_model(model::Input::Action(req), win, cx);
            }
        }
    }

    fn try_template(
        &mut self,
        input: &str,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<bool, String> {
        let explicit = input.strip_prefix("使用模板");
        let launch = input.strip_prefix("打开工具");
        if self.engine.owner == Owner::Mcp
            || (self.engine.owner != Owner::Demo && explicit.is_none() && launch.is_none())
        {
            return Ok(false);
        }
        self.library.refresh_plugins();
        self.sync_plugins();
        let query = explicit
            .or(launch)
            .unwrap_or(input)
            .trim_start_matches([' ', '：', ':'])
            .trim();
        let selected = self.library.plugins.by_name(query).or_else(|| {
            if explicit.is_some() || launch.is_some() {
                return None;
            }
            self.library.plugins.all().iter().find(|plugin| {
                input.contains(&plugin.name)
                    || plugin.aliases.iter().any(|alias| input.contains(alias))
            })
        });
        let Some(plugin) = selected else {
            if explicit.is_none() && launch.is_none() {
                return Ok(false);
            }
            return Err("未找到这个模板。按 Ctrl + N 查看模板名称和快捷指令".into());
        };
        if launch.is_some() || (explicit.is_none() && self.library.plugins.by_name(query).is_some())
        {
            self.open_tool(query, win, cx);
            return Ok(true);
        }
        self.engine.insert_template(plugin)?;
        self.log_only = false;
        self.inspector = Inspect::Data;
        self.log_scroll.set_offset(Point::default());
        self.engine
            .report(format!("已添加{}，数据保存在本机", plugin.name), true);
        Ok(true)
    }

    fn prompt(&mut self, win: &mut Window, cx: &mut Context<Self>) {
        let input = self.prompt.read(cx).value().trim().to_owned();
        if input.is_empty() {
            self.toast("请输入一条指令", false, win, cx);
            return;
        }
        if self.engine.saving_locally() {
            self.toast("本机保存尚未完成，请稍后再试", false, win, cx);
            return;
        }
        if self.engine.can_stop() {
            self.stop();
        }
        match self.try_template(&input, win, cx) {
            Ok(true) => {
                self.prompt
                    .update(cx, |state, cx| state.set_value("", win, cx));
                return;
            }
            Err(message) => {
                self.engine.report(message, false);
                return;
            }
            Ok(false) => {}
        }
        if self.engine.owner != Owner::Mcp
            && let Some(query) =
                weather::Query::parse(&input).or_else(|| self.weather.as_ref()?.with_city(&input))
        {
            self.run_weather(query, model::Input::Prompt(input), win, cx);
            self.prompt
                .update(cx, |state, context| state.set_value("", win, context));
            return;
        }
        match self.engine.owner {
            Owner::Mcp => {
                if let Err(msg) = self.engine.request_prompt(&input) {
                    self.engine.report(msg, false);
                    return;
                }
                self.conversation.begin(
                    &input,
                    "等待 Agent 响应",
                    self.engine.stream.trace.received,
                );
            }
            Owner::Model => self.run_model(model::Input::Prompt(input), win, cx),
            Owner::Demo => {
                let patterns: &[&[&str]] = &[
                    &["营收", "分析", "销售", "收入", "报表"],
                    &["画像", "客户", "跟进"],
                    &["任务", "待办", "清单"],
                    &["订阅", "席位", "注册", "表单"],
                    &["监控", "服务", "请求"],
                    &["差旅", "审批", "预算", "出差"],
                    &["会议", "纪要", "周会"],
                    &["空白", "清空"],
                ];
                if let Some(index) = patterns
                    .iter()
                    .position(|terms| terms.iter().any(|t| input.contains(t)))
                {
                    self.update_history(win, cx);
                    self.weather = None;
                    self.conversation.clear();
                    self.file_text = None;
                    self.engine.play_scene(index);
                } else if let Some((index, template)) = CATALOG
                    .iter()
                    .enumerate()
                    .find(|(_, template)| input.contains(&template.name))
                {
                    if self.shell.desktop.is_some() {
                        let node = Node {
                            id: String::new(),
                            parent_id: None,
                            kind: template.kind,
                            props: template.props.clone(),
                        };
                        if let Err(message) = self.engine.add_node(node) {
                            self.engine.report(message, false);
                            return;
                        }
                    } else {
                        self.open_editor(index, win, cx);
                    }
                } else {
                    self.toast(
                        "按 Ctrl + T 打开本机工具，或选择模型生成新工具。",
                        false,
                        win,
                        cx,
                    );
                    return;
                }
            }
        }
        self.prompt
            .update(cx, |state, cx| state.set_value("", win, cx));
    }

    fn go(&mut self, cmd: Cmd, at: Point<Pixels>, win: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        if matches!(
            cmd,
            Cmd::NewConversation
                | Cmd::SelectTab(_)
                | Cmd::CloseTab(_)
                | Cmd::ReopenTab
                | Cmd::ShiftTab(_)
        ) && !self.can_switch_tab(win, cx)
        {
            cx.notify();
            return;
        }
        if self.engine.saving_locally()
            && matches!(
                cmd,
                Cmd::Scene(_)
                    | Cmd::Replay
                    | Cmd::NewConversation
                    | Cmd::OpenTool(_)
                    | Cmd::Connection
                    | Cmd::TogglePanel(_)
                    | Cmd::RestorePanel(_)
                    | Cmd::AppendPanel(_)
            )
        {
            self.toast("本机保存尚未完成，请稍后再切换页面", false, win, cx);
            return;
        }
        if !matches!(cmd, Cmd::DeletePanel(_)) {
            self.history.deleting = None;
        }
        if matches!(
            cmd,
            Cmd::SubmitPrompt
                | Cmd::Scene(_)
                | Cmd::NewConversation
                | Cmd::Action(_)
                | Cmd::Insert
                | Cmd::Confirm
                | Cmd::Replay
        ) {
            self.history.change += 1;
            self.desktop.minimized = false;
        }
        if matches!(
            cmd,
            Cmd::Scene(_) | Cmd::SubmitPrompt | Cmd::Insert | Cmd::Replay | Cmd::NewConversation
        ) {
            self.desktop.collapsed = false;
        }
        if self.shell.is_bar()
            && matches!(
                cmd,
                Cmd::Compact
                    | Cmd::Help(_)
                    | Cmd::Inspector
                    | Cmd::History
                    | Cmd::Workbench
                    | Cmd::QuickMenu
                    | Cmd::Tools
                    | Cmd::OpenTool(_)
                    | Cmd::Board(_)
                    | Cmd::Scene(_)
                    | Cmd::Connection
                    | Cmd::Add
                    | Cmd::NewConversation
                    | Cmd::SubmitPrompt
            )
        {
            if !self.shell.toggle_bar(win, cx) {
                self.toast("无法恢复窗口，请重试", false, win, cx);
                return;
            }
            self.log_only = false;
        }
        if matches!(
            cmd,
            Cmd::Add
                | Cmd::Connection
                | Cmd::Inspector
                | Cmd::History
                | Cmd::Desktop
                | Cmd::Bar
                | Cmd::Scene(_)
                | Cmd::NewConversation
                | Cmd::SubmitPrompt
        ) {
            self.history.tab = None;
        }
        match cmd {
            Cmd::Help(topic) => {
                self.help = Some(topic);
                self.help_scroll = ScrollHandle::new();
                self.toast = None;
                win.focus(&self.modal_focus, cx);
            }
            Cmd::OpenManual => self.open_manual(win, cx),
            Cmd::Tools => {
                self.library.refresh_plugins();
                self.sync_plugins();
                self.open_menu(Cmd::Tools, at);
            }
            Cmd::OpenTool(id) => self.open_tool(&id, win, cx),
            Cmd::NewConversation => self.new_tab(win, cx),
            Cmd::SelectTab(index) => self.select_tab(index, win, cx),
            Cmd::CloseTab(index) => self.close_tab(index, true, win, cx),
            Cmd::ReopenTab => self.reopen_tab(win, cx),
            Cmd::ShiftTab(right) => self.tabs.shift(right),
            Cmd::Close => win.remove_window(),
            Cmd::CanvasWidth => {
                self.desktop.narrow = !self.desktop.narrow;
                self.desktop.minimized = false;
            }
            Cmd::History => self.toggle_history(win, cx),
            Cmd::HistoryPage(page) => self.load_history(page, win, cx),
            Cmd::HistoryMode(mode) => self.set_history_mode(mode, win, cx),
            Cmd::TogglePanel(id) => {
                if self.shell.desktop.is_some() && self.history.id() == Some(&id) {
                    self.desktop.minimized = !self.desktop.minimized;
                    self.history.change += 1;
                    win.focus(&self.prompt.focus_handle(cx), cx);
                } else {
                    self.restore_panel(id, false, win, cx)
                }
            }
            Cmd::RestorePanel(id) => self.restore_panel(id, false, win, cx),
            Cmd::AppendPanel(id) => self.restore_panel(id, true, win, cx),
            Cmd::DeletePanel(id) => self.delete_panel(id, false, win, cx),
            Cmd::MoveCard(..)
            | Cmd::HideCard(_)
            | Cmd::FloatCard(_)
            | Cmd::FoldCard(..)
            | Cmd::FoldCards(_)
            | Cmd::DockCards
            | Cmd::ShowHiddenCards => self.manage_card(cmd, win, cx),
            Cmd::DeleteCard(_)
            | Cmd::SearchRecords
            | Cmd::DeleteRecord
            | Cmd::SavePagePlugin
            | Cmd::ConfirmPanelDelete(_)
            | Cmd::GroupName(_)
            | Cmd::EditPanelName(_)
            | Cmd::EditGroupName(_)
            | Cmd::DissolveGroup(_) => self.open_edit(cmd, win, cx),
            Cmd::SharePlugin => self.toggle_plugin_sharing(),
            Cmd::SaveEdit | Cmd::GenerateAppend => {
                self.save_edit(matches!(cmd, Cmd::GenerateAppend), win, cx)
            }
            Cmd::Workbench => {
                let tab = self
                    .history
                    .tab
                    .is_none()
                    .then_some(history::Tab::Shortcuts);
                self.open_board(tab, win, cx);
            }
            Cmd::Board(tab) => self.open_board(Some(tab), win, cx),
            Cmd::PinPanel(..)
            | Cmd::MoveShortcut(..)
            | Cmd::SetGroup(..)
            | Cmd::Regroup(..)
            | Cmd::RenamePanel(..) => self.organize(cmd, win, cx),
            Cmd::FilterGroup(group) => self.filter_group(group, win, cx),
            Cmd::Browse(page) => self.browse(page, win, cx),
            Cmd::SetBackground(background) => self.choose_background(background, win, cx),
            Cmd::ChooseImage => self.choose_image(win, cx),
            Cmd::Backup => self.backup(win, cx),
            Cmd::SaveRecord => self.save_record(win, cx),
            Cmd::ClearRecordSearch => self.find_records(String::new(), win, cx),
            Cmd::UpdateRecord => self.update_record(win, cx),
            Cmd::ExportRecords => self.export_records(win, cx),
            Cmd::RecordPage(page) => self.load_records(page, win, cx),
            Cmd::ReadRecord(id) => self.read_record(id, false, win, cx),
            Cmd::FillRecord(id) => self.read_record(id, true, win, cx),
            Cmd::Desktop => {
                if !self.shell.toggle_desktop(win, cx) {
                    self.toast("无法切换桌面和窗口模式，请重试", false, win, cx);
                } else {
                    if self.shell.desktop.is_some() {
                        self.desktop.collapsed = false;
                        self.desktop.inspector = false;
                        self.inspector = Inspect::Text;
                    } else if self.inspector == Inspect::Text
                        && self.has_local_form()
                        && !self.conversation.active
                    {
                        self.inspector = Inspect::Data;
                    } else if self.inspector == Inspect::Text && !self.supports_summary() {
                        self.inspector = Inspect::Raw;
                    }
                    self.log_only = false;
                    win.focus(&self.prompt.focus_handle(cx), cx);
                }
            }
            Cmd::Connection => self.open_connection(win, cx),
            Cmd::SourceTab(tab) => self.source_tab(tab, win, cx),
            Cmd::ChooseDeepSeek => self.choose_deepseek(win, cx),
            Cmd::ChooseCli(kind) => self.choose_cli(kind, win, cx),
            Cmd::ScanCli => self.scan_cli(win, cx),
            Cmd::ApplyConnection(mock) => self.apply_connection(mock, win, cx),
            Cmd::Visibility => self.shell.toggle_visibility(),
            Cmd::Minimize => win.minimize_window(),
            Cmd::Maximize => self.shell.zoom(),
            Cmd::Pin => {
                if !self.shell.set_pin(!self.shell.pinned) {
                    self.engine.report("无法切换置顶状态", false);
                }
            }
            Cmd::Pass => self.pass(win, cx),
            Cmd::Bar if self.shell.desktop.is_some() => {
                self.desktop.collapsed = !self.desktop.collapsed;
                if self.desktop.collapsed {
                    self.toast = None;
                    win.focus(&self.focus, cx);
                } else {
                    win.focus(&self.prompt.focus_handle(cx), cx);
                }
            }
            Cmd::Bar => {
                if !self.shell.toggle_bar(win, cx) {
                    self.toast("无法切换指令栏和窗口模式，请重试", false, win, cx);
                } else {
                    win.focus(&self.prompt.focus_handle(cx), cx);
                }
                self.log_only = false;
            }
            Cmd::Compact => {
                self.log_only = false;
                if !self.shell.toggle_compact(win, cx) {
                    self.engine.report("请先还原窗口，再切换悬浮模式", false);
                } else {
                    win.focus(&self.prompt.focus_handle(cx), cx);
                }
            }
            Cmd::Inspector => {
                if self.shell.desktop.is_some() {
                    self.desktop.inspector = !self.desktop.inspector || self.desktop.collapsed;
                    self.desktop.keep_inspector_closed = !self.desktop.inspector;
                    self.desktop.collapsed = false;
                } else if Self::narrow(win) {
                    self.log_only = !self.log_only
                } else {
                    self.log_open = !self.log_open
                }
            }
            Cmd::ShowConversation => {
                self.desktop.inspector = !self.desktop.inspector
                    || self.desktop.collapsed
                    || self.inspector != Inspect::Text;
                self.desktop.keep_inspector_closed = !self.desktop.inspector;
                self.desktop.collapsed = false;
                self.inspector = Inspect::Text;
                self.follow = true;
                self.conversation.follow();
            }
            Cmd::Inspect(mode) => {
                if self.inspector != mode {
                    self.raw_log.clear();
                }
                self.inspector = mode;
                self.follow = true;
                self.log_scroll.set_offset(Point::default());
                if mode == Inspect::Text {
                    self.conversation.follow();
                }
            }
            Cmd::Follow => {
                self.follow = true;
                self.log_scroll.scroll_to_bottom();
                self.conversation.follow();
            }
            Cmd::CopyMcp => match agent::client_config() {
                Ok(data) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(data));
                    self.engine
                        .report("已复制 MCP 配置，可粘贴到 Agent 客户端", true);
                }
                Err(e) => self.engine.report(e, false),
            },
            Cmd::CopyProgramPath => match std::env::current_exe() {
                Ok(path) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(path.display().to_string()));
                    self.engine
                        .report(format!("已复制程序路径 · {}", path.display()), true);
                }
                Err(_) => self.engine.report("无法读取程序路径", false),
            },
            Cmd::Copy | Cmd::Export => {
                let data = if matches!(cmd, Cmd::Export) {
                    self.engine.stream.forest.snapshot()
                } else {
                    self.inspector_text()
                };
                if !data.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(data));
                    self.engine.report("已复制到剪贴板", true);
                } else {
                    self.engine.report("暂无可复制的内容", false);
                }
            }
            Cmd::Scene(index) => {
                self.stop();
                self.update_history(win, cx);
                self.conversation.clear();
                self.weather = None;
                self.file_text = None;
                self.engine.play_scene(index);
            }
            Cmd::Replay => {
                self.stop();
                self.update_history(win, cx);
                if let Some(index) = self.engine.scene {
                    self.engine.play_scene(index);
                } else if let Some(text) = self.file_text.clone() {
                    self.engine.play_custom(self.engine.title.clone(), text);
                }
            }
            Cmd::Watch => self.watch(win, cx),
            Cmd::SetSpeed(s) => {
                self.engine.speed = s;
            }
            Cmd::Pause => self.engine.pause_or_resume(),
            Cmd::Stop => {
                if self.engine.saving_locally() {
                    self.engine.report("正在写入本机记录，请稍候", true);
                } else {
                    self.stop();
                    self.engine.report("已中断，保留已生成的界面", true);
                }
            }
            Cmd::Faults => {
                self.inspector = Inspect::Raw;
                self.follow = true;
                self.engine.inject_faults();
                self.stage_scroll.scroll_to_bottom();
                self.engine
                    .report("已注入 3 条坏节点和 1 条正常节点", false);
            }
            Cmd::SubmitPrompt => self.prompt(win, cx),
            Cmd::UndoPageEdit => self.undo_page_edit(),
            Cmd::AttachOutline => {
                if self.can_attach_outline() {
                    self.dialog.include_outline = !self.dialog.include_outline;
                    self.toast(
                        if self.dialog.include_outline {
                            "追问将附上本页组件 ID、类型和层级，不含正文、填写值或记录"
                        } else {
                            "已关闭附加页面结构"
                        },
                        true,
                        win,
                        cx,
                    );
                    win.focus(&self.prompt.focus_handle(cx), cx);
                }
            }
            Cmd::DraftRedesign => {
                if self.can_continue_model() && !self.engine.can_stop() {
                    let prompt = self.prompt.read(cx).value().to_string();
                    if model::PageEdit::from_prompt(&prompt) != model::PageEdit::Redesign {
                        let draft = format!("重新设计本页，{prompt}");
                        self.prompt.update(cx, |s, cx| s.set_value(draft, win, cx));
                    }
                    win.focus(&self.prompt.focus_handle(cx), cx);
                    self.toast(
                        "可补充新布局要求，发送后将生成独立页面，旧版留在历史中",
                        true,
                        win,
                        cx,
                    );
                }
            }
            Cmd::RepairResponse => {
                if self.can_repair_response() {
                    // This action is user-initiated. Leave any text currently in
                    // the composer intact and do not replay a previous action.
                    self.run_model(model::Input::Prompt(
                        "根据上一轮的要求和校验提示，修复未生效的组件和引用，保留其他正确内容。".into()
                    ), win, cx);
                }
            }
            Cmd::AttachForm => {
                if self.can_attach_form() {
                    self.dialog.include_form = !self.dialog.include_form;
                    let message = if self.dialog.include_form {
                        "本页追问将附上表单字段名、绑定和组件 ID，不含填写值和记录"
                    } else {
                        "已关闭历史表单结构附加"
                    };
                    self.toast(message, true, win, cx);
                    win.focus(&self.prompt.focus_handle(cx), cx);
                }
            }
            Cmd::Action(id) => {
                self.follow = true;
                if !self.can_submit_panel(&id) {
                    self.engine
                        .report("此面板来自其他来源，请先选择原模型再从历史打开", false);
                } else if let Err(e) = self.engine.action(&id) {
                    self.engine.report(e, false);
                } else {
                    if let Some(cancel) = self.cancel_model.take() {
                        cancel.close();
                    }
                    self.dispatch_action(win, cx);
                }
            }
            Cmd::Confirm => {
                self.engine.confirm();
                win.focus(&self.focus, cx);
                self.dispatch_action(win, cx);
            }
            Cmd::Dismiss if self.help.take().is_some() => {
                win.focus(&self.prompt.focus_handle(cx), cx);
            }
            Cmd::Dismiss => {
                self.close_edit();
                self.discard_correction();
                self.engine.dismiss();
                self.editor = None;
                self.calendar = None;
                self.connection = None;
                win.focus(&self.focus, cx);
            }
            Cmd::DismissNotice => self.toast = None,
            Cmd::Toggle(path) => {
                let val = self
                    .engine
                    .stream
                    .model
                    .get(&path)
                    .as_bool()
                    .unwrap_or_default();
                self.set_field(&path, json!(!val));
            }
            Cmd::Check(path, index) => {
                let model = &mut self.engine.stream.model;
                let mut items = model.get(&path).clone();
                if let Some(item) = items.get_mut(index).filter(|i| i.is_object()) {
                    item["done"] = json!(item["done"] != true);
                    self.set_field(&path, items);
                }
            }
            Cmd::KeepSelection => (),
            Cmd::SelectOption { id, path, value } => {
                // A streamed revision may have replaced the open menu's field.
                if let Some(node) = self.engine.stream.forest.nodes.get(&id)
                    && node.text("inputType") == "select"
                    && node.bind().as_deref() == Some(path.as_str())
                    && node.array("options").iter().any(|option| option == &value)
                {
                    self.set_field(&path, json!(value));
                }
            }
            Cmd::ChooseDate(id) => self.open_calendar(&id, win, cx),
            Cmd::ApplyDate(clear) => self.apply_date(clear, win, cx),
            Cmd::ExpandText(id) => {
                if !self.expanded_text.remove(&id) {
                    self.expanded_text.insert(id);
                }
            }
            Cmd::Add => self.open_editor(0, win, cx),
            Cmd::Template(i) => self.open_editor(i, win, cx),
            Cmd::Paste => self.open_editor(CATALOG.len(), win, cx),
            Cmd::Insert => self.insert_editor(win, cx),
            Cmd::SaveTemplate => self.save_template(win, cx),
            Cmd::CancelSave => {
                if let Some(b) = &mut self.editor {
                    b.naming = None;
                    b.error.clear();
                    win.focus(&self.modal_focus, cx);
                }
            }
            Cmd::SetParent(parent) => {
                if let Some(editor) = self.editor.as_mut() {
                    editor.parent = parent;
                }
            }
            Cmd::Parent
            | Cmd::TabList
            | Cmd::Select(_)
            | Cmd::Scenes
            | Cmd::Settings
            | Cmd::Speed
            | Cmd::CardMenu(_)
            | Cmd::FoldMenu
            | Cmd::HistoryOptions
            | Cmd::HistoryStack
            | Cmd::QuickMenu
            | Cmd::PanelMenu(_)
            | Cmd::GroupMenu(_)
            | Cmd::FilterMenu
            | Cmd::Background => self.open_menu(cmd, at),
        }
        self.last_frame = Instant::now();
        self.after_change(win, cx);
    }

    fn on_key(&mut self, e: &KeyDownEvent, win: &mut Window, cx: &mut Context<Self>) {
        let key = e.keystroke.key.as_str();
        let mods = e.keystroke.modifiers;
        let at = point(px(12.), px(56.));
        let cmd = if let Some(m) = &mut self.menu {
            let len = m.items.len().max(1);
            match key {
                "escape" => {
                    self.menu = None;
                    None
                }
                "up" => {
                    m.selected = (m.selected + len - 1) % len;
                    m.scroll.scroll_to_item(m.selected);
                    None
                }
                "down" => {
                    m.selected = (m.selected + 1) % len;
                    m.scroll.scroll_to_item(m.selected);
                    None
                }
                "enter" => m.items.get(m.selected).map(|i| i.2.clone()),
                _ => return,
            }
        } else if self.modal_open() {
            match key {
                "f1" if self.help.is_some() && !e.is_held => Some(Cmd::Dismiss),
                "escape" if self.editor.as_ref().is_some_and(|b| b.naming.is_some()) => {
                    Some(Cmd::CancelSave)
                }
                "escape" => Some(Cmd::Dismiss),
                "enter" if self.calendar.is_some() && !e.is_held => Some(Cmd::ApplyDate(false)),
                "enter" if self.edit_submit_key(mods.control) && !e.is_held => Some(Cmd::SaveEdit),
                "enter"
                    if self.editor.as_ref().is_some_and(|b| b.naming.is_some())
                        && !e.is_held
                        && !mods.control =>
                {
                    Some(Cmd::SaveTemplate)
                }
                "enter" if self.engine.confirmation.is_some() && !e.is_held => Some(Cmd::Confirm),
                "enter" if mods.control && self.editor.is_some() => Some(Cmd::Insert),
                _ => return,
            }
        } else if key == "f1" && !e.is_held {
            Some(Cmd::Help(help::Topic::Start))
        } else if key == "escape" && self.history.tab.is_some() {
            Some(Cmd::Workbench)
        } else if key == "escape" && self.history.deleting.is_some() {
            self.history.deleting = None;
            None
        } else if key == "escape" && self.engine.can_stop() {
            Some(Cmd::Stop)
        } else if mods.control && !e.is_held {
            match key {
                "r" if self.engine.owner == Owner::Demo => Some(Cmd::Replay),
                "j" if mods.shift && self.engine.owner != Owner::Mcp => Some(Cmd::QuickMenu),
                "j" if self.engine.owner != Owner::Mcp => Some(Cmd::Workbench),
                "h" if mods.shift && self.engine.owner != Owner::Mcp => {
                    Some(Cmd::Board(history::Tab::History))
                }
                "h" if self.engine.owner != Owner::Mcp => Some(Cmd::History),
                "l" if mods.shift => Some(Cmd::Board(history::Tab::Cards)),
                "g" if mods.shift && self.shell.desktop.is_some() => Some(Cmd::Background),
                "d" if mods.shift && !self.shell.is_bar() => Some(Cmd::Desktop),
                "f" if mods.shift && self.shell.desktop.is_some() => Some(Cmd::CanvasWidth),
                "b" if mods.shift => Some(Cmd::Bar),
                "b" => Some(Cmd::Inspector),
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9"
                    if self.engine.owner == Owner::Model =>
                {
                    key.parse()
                        .ok()
                        .and_then(|number| self.tabs.numbered_tab(number))
                        .map(Cmd::SelectTab)
                }
                "pageup" | "pagedown" if self.engine.owner != Owner::Mcp => {
                    Some(Cmd::SelectTab(self.tabs.neighbor(key == "pageup")))
                }
                "tab" if self.engine.owner != Owner::Mcp => {
                    Some(Cmd::SelectTab(self.tabs.neighbor(mods.shift)))
                }
                "w" if self.engine.owner != Owner::Mcp => Some(Cmd::CloseTab(self.tabs.active())),
                "t" if mods.shift && self.engine.owner != Owner::Mcp => Some(Cmd::ReopenTab),
                "t" if self.engine.owner != Owner::Mcp => Some(Cmd::Tools),
                "n" if mods.shift && self.engine.owner != Owner::Mcp => Some(Cmd::NewConversation),
                "n" => Some(Cmd::Add),
                "s" if mods.shift && self.engine.owner != Owner::Mcp => Some(Cmd::SavePagePlugin),
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8"
                    if self.engine.owner == Owner::Demo =>
                {
                    Some(Cmd::Scene(key.parse::<usize>().unwrap() - 1))
                }
                _ => return,
            }
        } else {
            return;
        };
        win.prevent_default();
        cx.stop_propagation();
        if let Some(cmd) = cmd {
            self.go(cmd, at, win, cx)
        }
        cx.notify();
    }

    fn watch(&mut self, win: &Window, cx: &mut Context<Self>) {
        if self.engine.external_id().is_some() {
            self.stop();
            self.engine.report("已停止采样，保留最后一组读数", true);
            return;
        }
        let id = match self.engine.start_monitor() {
            Ok(id) => id,
            Err(e) => {
                self.engine.report(e, false);
                return;
            }
        };
        if self.shell.desktop.is_none() {
            self.inspector = Inspect::Raw;
        }
        self.follow = true;
        self.last_frame = Instant::now();
        cx.spawn_in(win, async move |view, cx| {
            loop {
                let Ok(Ok(lines)) = view.update(cx, |view, _| view.engine.next_sample(id)) else {
                    break;
                };
                // Each batch has both fragmented lines and complete records.
                // Sleep between batches instead of redrawing an idle chart.
                for chunk in lines.as_bytes().chunks(85) {
                    let sent = view.update_in(cx, |view, win, cx| {
                        if view.engine.external_id() != Some(id) {
                            return false;
                        }
                        let now = Instant::now();
                        view.engine.advance(now - view.last_frame);
                        view.last_frame = now;
                        if view.engine.external_chunk(id, chunk).is_err() {
                            return false;
                        }
                        view.after_change(win, cx);
                        true
                    });
                    if !matches!(sent, Ok(true)) {
                        return;
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(28))
                        .await;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(580))
                    .await;
            }
        })
        .detach();
    }

    fn schedule(&mut self, win: &Window, cx: &Context<Self>) {
        if self.scheduled || (self.first_draw.is_some() && !self.engine.ticking()) {
            return;
        }
        self.scheduled = true;
        let view = cx.weak_entity();
        win.on_next_frame(move |win, cx| {
            let _ = view.update(cx, |this, cx| {
                this.scheduled = false;
                let now = Instant::now();
                if this.first_draw.is_none() {
                    this.first_draw = Some(this.started.elapsed().as_millis());
                    this.last_frame = now;
                }
                if this.engine.ticking() {
                    this.engine.advance(now - this.last_frame);
                }
                this.last_frame = now;
                this.after_change(win, cx);
            });
        });
    }
}

impl Render for View {
    fn render(&mut self, win: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.schedule(win, cx);
        self.fit_history(win, cx);
        self.fit_background(win, cx);
        if let Some(d) = &mut self.diagnostics {
            d.observe(win, &self.engine, self.started, self.first_draw);
        }
        if self.shell.is_bar() {
            return self.bar(win, cx).into_any_element();
        }
        let mut surface = if self.shell.desktop.is_some() {
            self.desktop_view(win, cx)
        } else {
            self.workspace(win, cx)
        };
        if self.history.tab.is_some() {
            surface = surface.child(self.organizer(win, cx));
        }
        if self.editing_history() {
            surface = surface.child(self.edit_form(win, cx));
        }
        if self.editor.is_some() {
            surface = surface.child(self.builder(win, cx));
        }
        if self.calendar.is_some() {
            surface = surface.child(self.calendar_picker(win, cx));
        }
        if self.connection.is_some() {
            surface = surface.child(self.connection_form(win, cx));
        }
        if self.engine.confirmation.is_some() {
            surface = surface.child(self.confirmation(win, cx));
        }
        if let Some(topic) = self.help {
            surface = surface.child(self.help_window(topic, win, cx));
        }
        if self.menu.is_some() {
            surface = surface.child(self.popup(win, cx));
        }
        if self.toast.is_some() && !(self.shell.desktop.is_some() && self.desktop.collapsed) {
            surface = surface.child(self.notification(win, cx));
        }
        surface.into_any_element()
    }
}

impl View {
    fn workspace(&mut self, win: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let log = self.log_visible(win);
        let show_stage = !Self::narrow(win) || !log;
        let mut main = div().flex().flex_1().min_h_0().min_w_0();
        if show_stage {
            main = main.child(self.stage(win, cx));
        }
        if log {
            if self.is_home() {
                main = main.child(self.home_side(win, cx));
            } else {
                main = main.child(self.inspector(win, cx));
            }
        }
        column()
            .id("convo")
            .relative()
            .size_full()
            .overflow_hidden()
            .font_family(FONT)
            .text_size(px(14.))
            .text_color(rgb(INK))
            .bg(rgba(if self.shell.compact {
                0xf4f7fcd4
            } else {
                0xf4f7fcf7
            }))
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::on_key))
            .child(self.header(win, cx))
            .child(main)
    }
}
