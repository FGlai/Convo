use super::*;
use convo::{catalog::Template, templates::Plugin};
use gpui_kit::base::FocusTrapElement;
use serde_json::Map;

pub(super) struct Builder {
    selected: usize,
    spec: Option<Template>,
    form: Option<Plugin>,
    pub parent: Option<String>,
    pub naming: Option<Entity<InputState>>,
    fields: Vec<(String, Control)>,
    pub(super) error: String,
    scroll: ScrollHandle,
}

fn name(k: &str) -> &str {
    match k {
        "title" => "标题",
        "subtitle" => "副标题",
        "label" => "标签",
        "text" => "内容",
        "variant" => "样式",
        "message" => "提示内容",
        "cols" => "列数（1–4）",
        "columns" => "列名",
        "value" => "值",
        "delta" => "变化",
        "tone" => "颜色",
        "spark" => "迷你折线",
        "items" => "列表项",
        "unit" => "单位",
        "rows" => "表格行",
        "data" => "图表数据",
        "actionId" => "动作",
        "context" => "请求参数",
        "bind" => "绑定路径",
        "inputType" => "输入类型",
        "name" => "名称",
        "author" => "署名",
        "confirm" => "确认提示",
        "placeholder" => "占位文字",
        "options" => "选项",
        "badge" => "角标",
        "tooltip" => "悬停说明",
        _ => k,
    }
}
impl View {
    pub(super) fn open_editor(&mut self, index: usize, win: &mut Window, cx: &mut Context<Self>) {
        if self.editor.is_none() {
            self.library.refresh();
            self.sync_plugins();
        }
        let mut fields = Vec::new();
        let parent = self.editor.as_ref().and_then(|e| e.parent.clone());
        let scroll = self
            .editor
            .as_ref()
            .map(|e| e.scroll.clone())
            .unwrap_or_default();
        let saved = index
            .checked_sub(CATALOG.len() + 1)
            .and_then(|i| self.library.entries.get(i));
        let form = index
            .checked_sub(CATALOG.len() + 1 + self.library.entries.len())
            .and_then(|i| self.library.plugins.all().get(i))
            .cloned();
        let spec = CATALOG.get(index).cloned().or_else(|| {
            let saved = saved?;
            let node = Node::parse(&saved.source).ok()?;
            Some(Template {
                name: saved.name.clone(),
                props: node.props,
                kind: node.kind,
                group: "我的模板".into(),
                icon: "blocks".into(),
            })
        });
        if let Some(t) = &spec {
            for (k, v) in &t.props {
                let field = if v.is_object() || v.is_array() {
                    Control::Multi(cx.new(|cx| {
                        TextareaState::new(win, cx)
                            .rows(4)
                            .default_value(v.to_string())
                    }))
                } else {
                    let s = if let Some(s) = v.as_str() {
                        s.to_string()
                    } else {
                        v.to_string()
                    };
                    Control::Single(cx.new(|cx| InputState::new(win, cx).default_value(s)))
                };
                fields.push((k.clone(), field));
            }
        } else if form.is_none() {
            let raw = saved
                .map(|s| s.instantiate(&self.engine.stream.forest))
                .unwrap_or_default();
            fields.push(("ndjson".into(),Control::Multi(cx.new(|cx|TextareaState::new(win,cx).rows(11)
                .default_value(raw)
                .placeholder(r#"{"id":"hello","parentId":null,"type":"text","props":{"text":"你好，Convo"}}"#)))));
        }
        self.editor = Some(Builder {
            selected: index,
            spec,
            form,
            naming: None,
            parent,
            fields,
            error: String::new(),
            scroll,
        });
        win.focus(&self.modal_focus, cx);
    }

    fn editor_source(b: &Builder, cx: &Context<Self>) -> Result<String, String> {
        let source = b.spec.as_ref();
        let mut props = Map::new();
        for (key, input) in &b.fields {
            let raw = match input {
                Control::Single(e) => e.read(cx).value(),
                Control::Multi(e) => e.read(cx).value(),
            };
            let Some(spec) = source else {
                return Ok(raw.to_string());
            };
            let v = if spec.props[key].is_string() {
                json!(raw.to_string())
            } else {
                serde_json::from_str(&raw)
                    .map_err(|_| format!("「{}」需要有效的 JSON 值", name(key)))?
            };
            props.insert(key.clone(), v);
        }
        let spec = source.ok_or("请选择组件")?;
        let node = Node {
            id: "component".into(),
            parent_id: None,
            kind: spec.kind,
            props,
        };
        node.validate()?;
        serde_json::to_string(&node).map_err(|e| e.to_string())
    }

    pub(super) fn save_template(&mut self, win: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = &mut self.editor else { return };
        let Some(field) = &b.naming else {
            b.error.clear();
            let field = cx.new(|cx| InputState::new(win, cx).placeholder("模板名称"));
            win.focus(&field.focus_handle(cx), cx);
            b.naming = Some(field);
            return;
        };
        let label = field.read(cx).value().trim().to_string();
        let result = Self::editor_source(b, cx).and_then(|raw| self.library.save(&label, &raw));
        match result {
            Ok(()) => {
                b.naming = None;
                b.error.clear();
                b.scroll.set_offset(Point::default());
                if b.selected > CATALOG.len() {
                    b.selected += 1;
                }
                win.focus(&self.modal_focus, cx);
                self.engine
                    .report(format!("已保存到「我的模板」 · {label}"), true);
            }
            Err(msg) => b.error = msg,
        }
    }

    pub(super) fn insert_editor(&mut self, win: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = &self.editor else { return };
        let before = self.engine.stream.trace.errors;
        let plugin = b.form.is_some();
        let result = if let Some(form) = &b.form {
            self.engine.insert_template(form)
        } else {
            Self::editor_source(b, cx).and_then(|raw| {
                if b.spec.is_some() {
                    let mut node = Node::parse(&raw)?;
                    node.id.clear();
                    node.parent_id = b.parent.clone();
                    self.engine.add_node(node)?;
                } else {
                    self.engine.insert(&raw, Origin::Editor)?;
                }
                Ok(())
            })
        };
        match result {
            Err(msg) => {
                if let Some(b) = &mut self.editor {
                    b.error = msg
                }
            }
            Ok(()) => {
                self.editor = None;
                self.log_only = false;
                self.inspector = if plugin { Inspect::Data } else { Inspect::Raw };
                self.log_scroll.set_offset(Point::default());
                self.follow = true;
                win.focus(&self.focus, cx);
                let count = self.engine.stream.trace.errors - before;
                let last = self.engine.stream.last_id.clone();
                if let Some(mut root) = last {
                    while let Some(p) = self
                        .engine
                        .stream
                        .forest
                        .nodes
                        .get(&root)
                        .and_then(|n| n.parent_id.as_ref())
                    {
                        root = p.clone();
                    }
                    if let Some(idx) = self
                        .engine
                        .stream
                        .forest
                        .roots()
                        .iter()
                        .position(|id| *id == root)
                    {
                        self.stage_scroll.scroll_to_item(idx);
                    }
                }
                if count == 0 {
                    self.engine.report("已添加到画布", true);
                } else {
                    self.engine
                        .report(format!("已导入，隔离了 {count} 条无效节点"), false);
                }
            }
        }
    }
    pub(super) fn builder(&self, win: &Window, cx: &Context<Self>) -> impl IntoElement {
        let b = self.editor.as_ref().expect("open component editor");
        let spec = b.spec.as_ref();
        let saved = b
            .selected
            .checked_sub(CATALOG.len() + 1)
            .and_then(|i| self.library.entries.get(i));
        let title = spec
            .map(|t| t.name.as_str())
            .or_else(|| b.form.as_ref().map(|form| form.name.as_str()))
            .or_else(|| saved.map(|s| s.name.as_str()))
            .unwrap_or("粘贴 NDJSON");
        let size = win.viewport_size();
        let narrow = size.width < px(640.);
        let mut list = column()
            .id("gallery")
            .track_scroll(&b.scroll)
            .overflow_y_scroll()
            .w(px(if narrow { 116. } else { 178. }))
            .flex_shrink_0()
            .bg(rgb(0xf6f8fc))
            .border_r_1()
            .border_color(rgb(LINE))
            .gap(px(2.))
            .p(px(9.));
        let paste = button(
            "paste",
            "braces",
            if narrow { "导入" } else { "粘贴 NDJSON" },
            if b.selected == CATALOG.len() {
                Button::Soft
            } else {
                Button::Plain
            },
        )
        .mb(px(7.))
        .px(px(7.));
        list = list.child(self.command(paste, Cmd::Paste, cx));
        let heading = |label: &'static str| {
            text(label, 11., QUIET)
                .mx(px(10.))
                .mb(px(4.))
                .flex_shrink_0()
        };
        let entry = |key: usize, glyph: &str, name: &str| {
            let on = b.selected == key;
            let tile = row()
                .id(("preset", key))
                .h(px(35.))
                .flex_shrink_0()
                .gap(px(8.))
                .px(px(9.))
                .rounded(px(8.))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(0xe9eff9)))
                .when(on, |d| d.bg(rgb(0xe4ecff)))
                .when(!narrow, |d| {
                    d.child(icon(glyph, 15., if on { BLUE } else { MUTED }))
                })
                .child(strong(name.to_owned(), 13., if on { BLUE } else { INK }).truncate());
            self.command(tile, Cmd::Template(key), cx)
        };
        if !self.library.entries.is_empty() {
            list = list.child(heading("我的模板"));
        }
        for (i, t) in self.library.entries.iter().enumerate() {
            let key = CATALOG.len() + 1 + i;
            list = list.child(entry(key, "blocks", &t.name));
        }
        if self.engine.owner != Owner::Mcp {
            list = list.child(heading("模板插件"));
            for (i, plugin) in self.library.plugins.all().iter().enumerate() {
                let key = CATALOG.len() + 1 + self.library.entries.len() + i;
                list = list.child(entry(key, &plugin.icon, &plugin.name));
            }
        }
        let mut last = "";
        for (i, t) in CATALOG.iter().enumerate() {
            if t.group != last {
                list = list.child(
                    text(t.group.clone(), 11., QUIET)
                        .mx(px(10.))
                        .mt(px(9.))
                        .mb(px(4.))
                        .flex_shrink_0(),
                );
                last = &t.group;
            }
            let selected = b.selected == i;
            let color = if selected { BLUE } else { 0x45546b };
            let tile = row()
                .id(("template", i))
                .h(px(35.))
                .flex_shrink_0()
                .gap(px(8.))
                .px(px(9.))
                .rounded(px(8.))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(0xe9eff9)))
                .when(selected, |d| d.bg(rgb(0xe4ecff)))
                .child(icon(&t.icon, 15., color))
                .child(strong(t.name.clone(), 13., color).truncate())
                .when(selected && !narrow, |d| {
                    d.child(gap()).child(icon("check", 14., BLUE))
                });
            list = list.child(self.command(tile, Cmd::Template(i), cx));
        }
        let mut form = column()
            .id(("form", b.selected))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(if narrow { 14. } else { 22. }))
            .gap(px(15.));
        let mut heading = row().gap(px(9.)).child(strong(title.to_owned(), 17., INK));
        if let Some(t) = spec {
            let k = serde_json::to_value(t.kind).unwrap_or_default();
            heading = heading.child(pill(
                k.as_str().unwrap_or_default().to_owned(),
                BLUE,
                BLUE_BG,
            ));
        }
        form = form.child(heading);
        if spec.is_some() {
            let label = b.parent.clone().unwrap_or_else(|| "画布根节点".into());
            let parent = button("parent", "", "", Button::Plain)
                .w_full()
                .px(px(11.))
                .justify_between()
                .child(text(label, 13., INK).truncate())
                .child(icon("chevron-down", 15., MUTED));
            form = form.child(
                column()
                    .gap(px(6.))
                    .flex_shrink_0()
                    .child(text("添加到", 12., MUTED))
                    .child(self.command(parent, Cmd::Parent, cx)),
            );
        } else if let Some(preset) = &b.form {
            form = form.child(text(preset.description.clone(), 13., MUTED));
            let required: Vec<_> = preset.required_fields().collect();
            let mut preview = column().gap(px(8.)).flex_shrink_0();
            for node in preset.nodes() {
                if node.kind == Kind::Card && node.parent_id.is_some() {
                    preview = preview.child(strong(node.label("title"), 13., BLUE).mt(px(6.)));
                }
                let field_type = match (node.kind, node.text("inputType")) {
                    (Kind::Toggle, _) => "开关",
                    (Kind::Field, "select") => "单选",
                    (Kind::Field, "number") => "数字",
                    (Kind::Field, "date") => "日期",
                    (Kind::Field, "datetime") => "日期时间",
                    (Kind::Field, "textarea") => "多行文本",
                    (Kind::Field, _) => "文本",
                    (Kind::Metric, _) => "指标",
                    (Kind::Table, _) => "表格",
                    (Kind::Chart, _) if node.text("chartStyle") == "bar" => "柱状图",
                    (Kind::Chart, _) => "折线图",
                    (Kind::Progress, _) => "进度条",
                    _ => continue,
                };
                preview = preview.child(
                    row()
                        .justify_between()
                        .gap(px(8.))
                        .child(text(
                            if node.kind == Kind::Chart {
                                node.label("legend")
                            } else if node.text("label").is_empty() {
                                node.label("title")
                            } else {
                                node.label("label")
                            },
                            13.,
                            INK,
                        ))
                        .child(text(field_type, 12., MUTED)),
                );
            }
            form = form.child(preview);
            if !required.is_empty() {
                form = form.child(text(format!("必填项　{}", required.join("、")), 12., MUTED));
            }
            form = form.child(text(
                format!(
                    "快捷指令　使用模板 {}　·　{}",
                    preset.id,
                    if preset.agent_visible {
                        "Agent 可用"
                    } else {
                        "仅本机"
                    }
                ),
                12.,
                BLUE,
            ));
            if preset
                .nodes()
                .iter()
                .any(|node| node.text("actionId") == convo::actions::SAVE_LOCAL_FORM)
            {
                form = form.child(text(
                    "确认保存后，可在「数据」中查看和回填本机记录。",
                    12.,
                    MUTED,
                ));
            }
        } else {
            form = form.child(text(
                "每行一个节点，使用相同的 id 可更新组件。错误行将显示为占位。",
                13.,
                MUTED,
            ));
        }
        for (k, input) in &b.fields {
            let control = match input {
                Control::Single(e) => Input::new(e).aria_label(k.clone()).into_any_element(),
                Control::Multi(e) => Textarea::new(e)
                    .aria_label(k.clone())
                    .h(px(if spec.is_some() { 108. } else { 275. }))
                    .into_any_element(),
            };
            let label = row()
                .gap(px(8.))
                .child(text(name(k).to_string(), 12.5, MUTED))
                .when(spec.is_some(), |d| {
                    d.child(text(k.clone(), 12., QUIET).font_family(MONO))
                });
            form = form.child(
                column()
                    .flex_shrink_0()
                    .gap(px(6.))
                    .child(label)
                    .child(control),
            );
        }
        let mut foot = column()
            .flex_shrink_0()
            .px(px(16.))
            .py(px(15.))
            .gap(px(8.))
            .border_t_1()
            .border_color(rgb(LINE));
        if !b.error.is_empty() {
            foot = foot.child(
                text(b.error.clone(), 12., RED)
                    .max_h(px(48.))
                    .overflow_hidden(),
            );
        }
        if let Some(naming) = &b.naming {
            foot = foot
                .child(text(
                    "将组件定义保存为本机 NDJSON 文件，包含填写的默认值。",
                    12.,
                    MUTED,
                ))
                .child(
                    row()
                        .gap(px(9.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(naming).aria_label("模板名称")),
                        )
                        .child(self.command(
                            button("cancel-name", "", "取消", Button::Plain),
                            Cmd::CancelSave,
                            cx,
                        ))
                        .child(self.command(
                            button("save-now", "check", "保存", Button::Primary),
                            Cmd::SaveTemplate,
                            cx,
                        )),
                );
        } else {
            let save = self.hint(
                button("save-as", "bookmark", "存为模板", Button::Soft),
                format!("保存到 {}", self.library.directory.display()),
            );
            foot = foot.child(
                row()
                    .gap(px(9.))
                    .when(b.form.is_none(), |row| {
                        row.child(self.command(save, Cmd::SaveTemplate, cx))
                    })
                    .child(gap())
                    .when(!narrow, |d| {
                        d.child(text(
                            if self.library.skipped == 0 {
                                "Ctrl + Enter".into()
                            } else {
                                format!("跳过 {} 个无效模板", self.library.skipped)
                            },
                            12.,
                            QUIET,
                        ))
                    })
                    .child(self.command(
                        button("cancel-editor", "", "取消", Button::Plain),
                        Cmd::Dismiss,
                        cx,
                    ))
                    .child(self.command(
                        button("commit-editor", "plus", "添加到画布", Button::Primary),
                        Cmd::Insert,
                        cx,
                    )),
            );
        }
        let width = (size.width - px(26.)).min(px(670.));
        let card = surface()
            .id("editor")
            .track_focus(&self.modal_focus)
            .tab_stop(false)
            .focus_trap("editor-trap", &self.modal_focus)
            .relative()
            .w(width)
            .h((size.height - px(46.)).min(px(683.)))
            .overflow_hidden()
            .rounded(px(18.))
            .children(self.shell.hit_area(18.))
            .shadow(depth(4))
            .occlude()
            .child(
                row()
                    .px(px(19.))
                    .gap(px(10.))
                    .h(px(59.))
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(icon("blocks", 19., BLUE))
                    .child(strong("组件与模板插件", 16., INK))
                    .child(text(
                        format!(
                            "{} 个模板",
                            CATALOG.len()
                                + self.library.entries.len()
                                + if self.engine.owner == Owner::Mcp {
                                    0
                                } else {
                                    self.library.plugins.all().len()
                                }
                        ),
                        12.,
                        MUTED,
                    ))
                    .child(gap())
                    .child(self.command(
                        button("close-builder", "x", "", Button::Subtle),
                        Cmd::Dismiss,
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(list.vertical_scrollbar(&b.scroll))
                    .child(form.overflow_y_scrollbar()),
            )
            .child(foot)
            .with_animation(
                "editor-in",
                Animation::new(Duration::from_millis(170)),
                |d, t| d.opacity((t * 3.).min(1.)).top(px((1. - t).powi(3) * 14.)),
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
