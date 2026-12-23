//! Explicit, session-only provider settings.
use super::*;
use gpui_kit::base::FocusTrapElement;

const DEEPSEEK_MODEL: &str = "deepseek-flash";

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Tab {
    Cli,
    Api,
}

#[derive(Default)]
pub(super) struct Sources {
    installed: Vec<cli::Installed>,
    scanning: bool,
    api: Option<model::ApiProvider>,
    last_cli: Option<cli::Config>,
}

pub(super) struct ConnectionForm {
    tab: Tab,
    selected: Option<cli::Kind>,
    list_scroll: ScrollHandle,
    cli_model: Entity<InputState>,
    endpoint: Entity<InputState>,
    model: Entity<InputState>,
    key: Entity<InputState>,
    key_env: Entity<InputState>,
    error: String,
}

impl ConnectionForm {
    fn api_provider(
        &self,
        previous: Option<&model::ApiProvider>,
        cx: &App,
    ) -> Result<model::ApiProvider, String> {
        let get = |field: &Entity<InputState>| field.read(cx).value().trim().to_string();
        let config = Config {
            endpoint: get(&self.endpoint),
            model: get(&self.model),
            api_key_env: get(&self.key_env),
            timeout_seconds: previous.map_or(90, |api| api.config().timeout_seconds),
        };
        let key = self.key.read(cx).value();
        let api = model::ApiProvider::for_session(config, key.trim(), previous)?;
        let url = api.config().validate()?;
        let key_env = &api.config().api_key_env;
        if !key_env.is_empty()
            && std::env::var(key_env)
                .ok()
                .is_none_or(|value| value.trim().is_empty())
        {
            return Err(
                "未找到指定的环境变量。可直接输入 API 密钥，或设置环境变量后重新启动程序。".into(),
            );
        }
        if url.host_str() == Some(model::DEEPSEEK_HOST)
            && key_env.is_empty()
            && !api.has_session_key()
        {
            return Err("请填写 DeepSeek API 密钥，或指定已设置的密钥环境变量。".into());
        }
        Ok(api)
    }
}

impl View {
    pub(super) fn source_label(&self) -> &'static str {
        match &self.config {
            Some(Provider::Cli(config)) => config.program.kind.label(),
            Some(Provider::Api(_)) => "模型 API",
            None if self.engine.owner == Owner::Mcp => "MCP",
            None => "本机工具",
        }
    }

    pub(super) fn scan_cli(&mut self, win: &Window, cx: &mut Context<Self>) {
        if self.sources.scanning {
            return;
        }
        self.sources.scanning = true;
        let discovery = cx.background_executor().spawn(async { cli::discover() });
        cx.spawn_in(win, async move |view, context| {
            let installed = discovery.await;
            let _ = view.update_in(context, |view, _, context| {
                view.sources.installed = installed;
                view.sources.scanning = false;
                if let Some(form) = view.connection.as_mut() {
                    if form.selected.is_none() {
                        form.selected = view.sources.installed.first().map(|item| item.kind);
                    } else if !view
                        .sources
                        .installed
                        .iter()
                        .any(|item| Some(item.kind) == form.selected)
                    {
                        form.selected = None;
                    }
                    if form.tab == Tab::Cli {
                        form.error.clear();
                    }
                }
                context.notify();
            });
        })
        .detach();
    }

    pub(super) fn source_tab(&mut self, tab: Tab, win: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = self.connection.as_mut() {
            form.tab = tab;
            form.error.clear();
            win.focus(&self.modal_focus, cx);
        }
    }

    pub(super) fn choose_cli(&mut self, kind: cli::Kind, win: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = self.connection.as_mut()
            && form.selected != Some(kind)
        {
            form.selected = Some(kind);
            form.error.clear();
            let model = self
                .sources
                .last_cli
                .as_ref()
                .filter(|config| config.program.kind == kind)
                .map(|config| config.model.clone())
                .unwrap_or_default();
            form.cli_model
                .update(cx, |field, context| field.set_value(model, win, context));
        }
    }

    pub(super) fn choose_deepseek(&mut self, win: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.connection.as_mut() else {
            return;
        };
        for (field, value) in [
            (&form.endpoint, model::DEEPSEEK_ENDPOINT),
            (&form.model, DEEPSEEK_MODEL),
            (&form.key, ""),
            (&form.key_env, ""),
        ] {
            field.update(cx, |state, cx| state.set_value(value, win, cx));
        }
        form.error.clear();
        win.focus(&form.key.focus_handle(cx), cx);
    }

    pub(super) fn remember_provider(&mut self) {
        match &self.config {
            Some(Provider::Api(config)) => self.sources.api = Some(config.clone()),
            Some(Provider::Cli(config)) => self.sources.last_cli = Some(config.clone()),
            None => {}
        }
    }

    pub(super) fn open_connection(&mut self, win: &mut Window, cx: &mut Context<Self>) {
        if self.engine.owner == Owner::Mcp {
            return;
        }
        self.remember_provider();
        let remembered = self.sources.api.as_ref();
        let active = remembered.map(model::ApiProvider::config);
        let endpoint = cx.new(|cx| {
            InputState::new(win, cx).default_value(
                active
                    .map(|c| c.endpoint.clone())
                    .unwrap_or_else(|| "http://127.0.0.1:11434/v1/chat/completions".into()),
            )
        });
        let model = cx.new(|cx| {
            InputState::new(win, cx)
                .placeholder("填写服务商提供的模型 ID")
                .default_value(active.map(|c| c.model.clone()).unwrap_or_default())
        });
        let key = cx.new(|cx| {
            InputState::new(win, cx).masked(true).placeholder(
                if remembered.is_some_and(model::ApiProvider::has_session_key) {
                    "留空沿用同一接口的密钥"
                } else {
                    "输入 API 密钥"
                },
            )
        });
        let key_env = cx.new(|cx| {
            InputState::new(win, cx)
                .placeholder("例如 DEEPSEEK_API_KEY")
                .default_value(active.map(|c| c.api_key_env.clone()).unwrap_or_default())
        });
        let list_scroll = ScrollHandle::new();
        if let Some(current) = self.sources.last_cli.as_ref()
            && let Some(index) = self
                .sources
                .installed
                .iter()
                .position(|item| item.kind == current.program.kind)
        {
            list_scroll.set_offset(point(px(0.), px(-62. * index.saturating_sub(1) as f32)));
        }
        self.connection = Some(ConnectionForm {
            list_scroll,
            tab: if matches!(self.config, Some(Provider::Api(_))) {
                Tab::Api
            } else {
                Tab::Cli
            },
            selected: self
                .sources
                .last_cli
                .as_ref()
                .map(|config| config.program.kind)
                .or_else(|| self.sources.installed.first().map(|item| item.kind)),
            cli_model: cx.new(|context| {
                InputState::new(win, context)
                    .placeholder("留空使用 CLI 默认模型")
                    .default_value(
                        self.sources
                            .last_cli
                            .as_ref()
                            .map(|config| config.model.clone())
                            .unwrap_or_default(),
                    )
            }),
            endpoint,
            model,
            key,
            key_env,
            error: String::new(),
        });
        win.focus(&self.modal_focus, cx);
        self.scan_cli(win, cx);
    }

    pub(super) fn apply_connection(
        &mut self,
        mock: bool,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = &mut self.connection else {
            return;
        };
        let provider = if mock {
            None
        } else if form.tab == Tab::Cli {
            let Some(program) = self
                .sources
                .installed
                .iter()
                .find(|program| Some(program.kind) == form.selected)
            else {
                form.error = "请先选择已安装的 CLI，或切换到模型 API".into();
                return;
            };
            let model = form.cli_model.read(cx).value();
            let config = match cli::Config::new(program.clone(), model.trim()) {
                Ok(config) => config,
                Err(message) => {
                    form.error = message;
                    return;
                }
            };
            Some(Provider::Cli(config))
        } else {
            match form.api_provider(self.sources.api.as_ref(), cx) {
                Ok(api) => Some(Provider::Api(api)),
                Err(message) => {
                    form.error = message;
                    return;
                }
            }
        };
        let keep_page = self.can_connect_tool()
            || provider
                .as_ref()
                .is_some_and(|next| self.reconnecting_page(next));
        self.connection = None;
        self.file_text = None;
        self.stop();
        self.update_history(win, cx);
        self.weather = None;
        self.conversation.clear();
        self.dialog.clear();
        self.config = provider;
        self.prepare_cli();
        win.focus(&self.prompt.focus_handle(cx), cx);
        if let Some(config) = &self.config {
            if keep_page {
                self.engine.reconnect(Owner::Model, config.title());
            } else {
                self.engine.clear_for_model(&config.title());
            }
            self.prompt.update(cx, |state, context| {
                state.set_placeholder("提问或描述你需要的界面…", win, context)
            });
            self.engine.report(
                if keep_page {
                    "已保留当前页面，可继续修改".to_owned()
                } else {
                    format!("已选择 {}，发送指令后开始生成", self.source_label())
                },
                true,
            );
        } else {
            if keep_page {
                self.engine.reconnect(Owner::Demo, "本机工具".into());
            } else {
                self.engine.clear_local();
            }
            self.prompt.update(cx, |state, context| {
                state.set_placeholder(LOCAL_HINT, win, context)
            });
            self.engine.report("已切换至本机工具", true);
        }
    }

    fn cli_options(&self, form: &ConnectionForm, cx: &Context<Self>) -> Div {
        let mut list = column().gap(px(6.)).child(
            row()
                .justify_between()
                .child(strong(
                    if self.sources.scanning {
                        "正在扫描本机 CLI…".into()
                    } else {
                        format!("已发现 {} 个 CLI", self.sources.installed.len())
                    },
                    13.,
                    INK,
                ))
                .child(self.command(
                    button("rescan", "refresh-cw", "重新扫描", Button::Subtle),
                    Cmd::ScanCli,
                    cx,
                )),
        );
        if self.sources.installed.is_empty() && !self.sources.scanning {
            list = list.child(text("未找到支持的 CLI。安装 Codex、Qwen Code、Claude Code、Gemini CLI 或 Ollama 后重新扫描，也可以使用模型 API。", 13., MUTED));
        }
        let mut choices = column()
            .id("cli-list")
            .h_full()
            .gap(px(6.))
            .overflow_y_scroll()
            .track_scroll(&form.list_scroll);
        for item in &self.sources.installed {
            let selected = form.selected == Some(item.kind);
            let path = item.path.display().to_string();
            let entry = row()
                .id(item.kind.id())
                .gap(px(10.))
                .h(px(56.))
                .flex_shrink_0()
                .px(px(12.))
                .rounded(px(10.))
                .border_1()
                .border_color(rgb(if selected { BLUE } else { LINE }))
                .when(selected, |entry| entry.bg(rgb(BLUE_BG)))
                .cursor_pointer()
                .hover(|style| style.bg(rgb(0xf0f4ff)))
                .child(icon("terminal", 17., if selected { BLUE } else { MUTED }))
                .child(
                    column()
                        .flex_1()
                        .min_w_0()
                        .child(strong(item.kind.label(), 13.5, INK))
                        .child(text(path.clone(), 11., MUTED).font_family(LATIN).truncate()),
                )
                .when(selected, |entry| entry.child(icon("check", 17., BLUE)));
            choices =
                choices.child(self.command(self.hint(entry, path), Cmd::ChooseCli(item.kind), cx));
        }
        if !self.sources.installed.is_empty() {
            list = list.child(
                div()
                    .h(px(120.))
                    .flex_shrink_0()
                    .child(choices.vertical_scrollbar(&form.list_scroll)),
            );
        }
        if form.selected.is_some() {
            let label = if form.selected == Some(cli::Kind::Ollama) {
                "模型 ID（必填）"
            } else {
                "模型 ID（可选）"
            };
            list = list
                .child(strong(label, 13., INK).mt(px(7.)))
                .child(Input::new(&form.cli_model).aria_label(label));
        }
        list.child(text("启用后会预热 Codex 或 Qwen，沿用 CLI 登录状态。发送指令或确认提交后，可能使用云端服务及额度。", 12., MUTED).mt(px(4.)))
    }

    pub(super) fn connection_form(&self, win: &Window, cx: &Context<Self>) -> impl IntoElement {
        let form = self.connection.as_ref().expect("connection settings");
        let width = (win.viewport_size().width - px(32.)).min(px(512.));
        let cli_tab = form.tab == Tab::Cli;
        let mut card = surface()
            .id("connect")
            .track_focus(&self.modal_focus)
            .tab_stop(false)
            .focus_trap("connect-trap", &self.modal_focus)
            .w(width)
            .h(px(510.).min(win.viewport_size().height - px(24.)))
            .max_h(win.viewport_size().height - px(24.))
            .overflow_y_scroll()
            .p(px(22.))
            .gap(px(16.))
            .rounded(px(17.))
            .children(self.shell.hit_area(17.))
            .shadow(depth(4))
            .occlude()
            .child(
                row()
                    .gap(px(10.))
                    .child(icon("plug", 19., BLUE))
                    .child(strong("选择模型", 18., INK))
                    .child(gap())
                    .when(!cli_tab, |header| {
                        header.child(self.command(
                            button("deepseek-preset", "", "DeepSeek", Button::Soft),
                            Cmd::ChooseDeepSeek,
                            cx,
                        ))
                    })
                    .child(self.command(
                        button("dismiss-link", "x", "", Button::Subtle),
                        Cmd::Dismiss,
                        cx,
                    )),
            )
            .child(
                row()
                    .gap(px(8.))
                    .child(
                        self.command(
                            button(
                                "cli-tab",
                                "terminal",
                                "本机 CLI",
                                if cli_tab { Button::Soft } else { Button::Plain },
                            )
                            .flex_1(),
                            Cmd::SourceTab(Tab::Cli),
                            cx,
                        ),
                    )
                    .child(
                        self.command(
                            button(
                                "api-tab",
                                "plug",
                                "模型 API",
                                if cli_tab { Button::Plain } else { Button::Soft },
                            )
                            .flex_1(),
                            Cmd::SourceTab(Tab::Api),
                            cx,
                        ),
                    ),
            );
        if cli_tab {
            card = card.child(self.cli_options(form, cx).flex_shrink_0());
        } else {
            let mut fields = column().flex_shrink_0().gap(px(8.));
            for (label, input) in [
                ("接口地址", &form.endpoint),
                ("模型名称", &form.model),
                ("API 密钥", &form.key),
                ("密钥环境变量名（可选）", &form.key_env),
            ] {
                fields = fields.child(
                    column()
                        .gap(px(4.))
                        .child(strong(label, 13., INK))
                        .child(Input::new(input).aria_label(label)),
                );
            }
            card = card.child(fields).child(text(
                "使用 Chat Completions 接口。指令和已提交的字段会发送至该地址。",
                12.,
                MUTED,
            ));
        }
        card = card
            .child(text(
                if self.can_connect_tool() {
                    "保留当前工具和草稿。配置仅在本次运行有效。"
                } else {
                    "切换到其他来源会另开页面，配置仅在本次运行有效。"
                },
                12.,
                MUTED,
            ))
            .when(!form.error.is_empty(), |d| {
                d.child(text(form.error.clone(), 12., RED))
            })
            .child(
                row()
                    .justify_between()
                    .gap(px(11.))
                    .flex_shrink_0()
                    .child(self.command(
                        button("mock", "cpu", "本机工具", Button::Plain),
                        Cmd::ApplyConnection(true),
                        cx,
                    ))
                    .child(self.command(
                        button(
                            "apply-model",
                            "check",
                            if cli_tab { "启用 CLI" } else { "启用 API" },
                            Button::Primary,
                        ),
                        Cmd::ApplyConnection(false),
                        cx,
                    )),
            );
        fill_box()
            .absolute()
            .inset_0()
            .occlude()
            .when(self.shell.desktop.is_none(), |backdrop| {
                backdrop.bg(rgba(0x17263e64))
            })
            .child(card)
    }
}
