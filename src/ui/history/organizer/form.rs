use super::*;
use gpui_kit::base::FocusTrapElement;

pub(in crate::ui::history) enum Edit {
    Group(String, Entity<InputState>),
    PanelName(String, Entity<InputState>),
    Plugin(Entity<InputState>, bool),
    GroupName(String, Entity<InputState>),
    Dissolve(String),
    Append(Entity<TextareaState>),
    RemoveCard(String),
    RemovePanel(String, String),
    RecordSearch(Entity<InputState>),
    RemoveRecord(storage::RecordContent),
}

impl View {
    pub(in crate::ui) fn editing_history(&self) -> bool {
        self.history.edit.is_some()
    }

    pub(in crate::ui) fn edit_submit_key(&self, control: bool) -> bool {
        matches!(
            &self.history.edit,
            Some(
                Edit::Group(..)
                    | Edit::PanelName(..)
                    | Edit::GroupName(..)
                    | Edit::Plugin(..)
                    | Edit::RecordSearch(_)
            )
        ) || (control && matches!(&self.history.edit, Some(Edit::Append(..))))
    }

    pub(in crate::ui) fn close_edit(&mut self) {
        self.history.edit = None;
    }

    pub(in crate::ui) fn toggle_plugin_sharing(&mut self) {
        if let Some(Edit::Plugin(_, public)) = &mut self.history.edit {
            *public = !*public;
        }
    }

    pub(in crate::ui) fn open_edit(&mut self, cmd: Cmd, win: &mut Window, cx: &mut Context<Self>) {
        let edit = match cmd {
            Cmd::SearchRecords => {
                let input = cx.new(|cx| {
                    InputState::new(win, cx)
                        .default_value(self.history.record_query.clone())
                        .placeholder("输入日期、金额、备注或提交名称")
                });
                win.focus(&input.focus_handle(cx), cx);
                input.update(cx, |state, cx| state.select_all(win, cx));
                Edit::RecordSearch(input)
            }
            Cmd::DeleteRecord => {
                let Some(selection) = &self.history.selected else {
                    return;
                };
                if self.engine.can_stop() {
                    self.toast("请等待当前操作完成", false, win, cx);
                    return;
                }
                win.focus(&self.modal_focus, cx);
                Edit::RemoveRecord(selection.record.clone())
            }
            Cmd::SavePagePlugin => {
                if self.engine.can_stop() || self.engine.stream.forest.roots().is_empty() {
                    self.toast("请先完成页面生成，再保存模板", false, win, cx);
                    return;
                }
                let field = cx
                    .new(|cx| InputState::new(win, cx).placeholder("输入模板名称，最多 40 个字符"));
                win.focus(&field.focus_handle(cx), cx);
                Edit::Plugin(field, false)
            }
            Cmd::GroupName(id) => {
                let field = cx.new(|cx| InputState::new(win, cx).placeholder("例如，产品研究"));
                win.focus(&field.focus_handle(cx), cx);
                Edit::Group(id, field)
            }
            Cmd::EditPanelName(id) => {
                let Some(panel) = self.history.panel(&id) else {
                    return;
                };
                let title = panel.title.clone();
                let field = cx.new(|cx| InputState::new(win, cx).default_value(title));
                win.focus(&field.focus_handle(cx), cx);
                field.update(cx, |state, cx| state.select_all(win, cx));
                Edit::PanelName(id, field)
            }
            Cmd::EditGroupName(group) => {
                let field = cx.new(|cx| InputState::new(win, cx).default_value(group.clone()));
                win.focus(&field.focus_handle(cx), cx);
                field.update(cx, |state, cx| state.select_all(win, cx));
                Edit::GroupName(group, field)
            }
            Cmd::DissolveGroup(group) => {
                win.focus(&self.modal_focus, cx);
                Edit::Dissolve(group)
            }
            Cmd::DeleteCard(id) => {
                win.focus(&self.modal_focus, cx);
                Edit::RemoveCard(id)
            }
            Cmd::ConfirmPanelDelete(id) => {
                win.focus(&self.modal_focus, cx);
                let title = self
                    .history
                    .panel(&id)
                    .map(|p| p.title.clone())
                    .unwrap_or_else(|| "此面板".into());
                Edit::RemovePanel(id, title)
            }
            _ => return,
        };
        self.history.change += 1;
        self.history.edit = Some(edit);
    }

    pub(in crate::ui) fn open_append(&mut self, win: &mut Window, cx: &mut Context<Self>) {
        if self.engine.can_stop() {
            self.toast("请先完成或停止当前操作", false, win, cx);
            return;
        }
        let text = cx.new(|cx| {
            TextareaState::new(win, cx)
                .rows(5)
                .placeholder("输入备注，也可以描述希望补充的内容…")
        });
        win.focus(&text.focus_handle(cx), cx);
        self.history.edit = Some(Edit::Append(text));
    }

    fn can_generate_append(&self) -> bool {
        self.engine.owner == Owner::Model
            && self.config.as_ref().is_some_and(|provider| {
                self.history.current.as_ref().is_some_and(|panel| {
                    panel.source == "local" || panel.source == provider.history_source()
                })
            })
    }

    pub(in crate::ui) fn save_edit(
        &mut self,
        generate: bool,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(edit) = &self.history.edit else {
            return;
        };
        match edit {
            Edit::RecordSearch(field) => {
                let query = field.read(cx).value().trim().to_owned();
                if query.chars().count() > 120 {
                    self.toast("搜索词最多 120 个字", false, win, cx);
                    return;
                }
                self.find_records(query, win, cx);
            }
            Edit::RemoveRecord(record) => self.remove_record(record.clone(), win, cx),
            Edit::Plugin(field, public) => {
                let name = field.read(cx).value().trim().to_string();
                if let Err(message) =
                    self.library
                        .save_page_plugin(&name, &self.engine.stream.forest, *public)
                {
                    self.toast(message, false, win, cx);
                    return;
                }
                self.sync_plugins();
                self.toast(
                    format!("已保存「{name}」。按 Ctrl + N 或输入「使用模板 {name}」复用"),
                    true,
                    win,
                    cx,
                );
            }
            Edit::Group(id, field) | Edit::GroupName(id, field) | Edit::PanelName(id, field) => {
                let name = field.read(cx).value().trim().to_string();
                let (limit, label) = if matches!(edit, Edit::PanelName(..)) {
                    (80, "面板")
                } else {
                    (40, "分组")
                };
                if name.is_empty()
                    || name.chars().count() > limit
                    || name.chars().any(char::is_control)
                {
                    self.toast(
                        format!("请输入 1 至 {limit} 个字符的{label}名称"),
                        false,
                        win,
                        cx,
                    );
                    return;
                }
                if name == "未分组" && !matches!(edit, Edit::PanelName(..)) {
                    self.toast("「未分组」为系统分组，请换一个名称", false, win, cx);
                    return;
                }
                let cmd = match edit {
                    Edit::PanelName(..) => Cmd::RenamePanel(id.clone(), name),
                    Edit::GroupName(..) => Cmd::Regroup(id.clone(), name),
                    _ => Cmd::SetGroup(id.clone(), name),
                };
                self.organize(cmd, win, cx);
            }
            Edit::Dissolve(name) => {
                self.organize(Cmd::Regroup(name.clone(), "未分组".into()), win, cx)
            }
            Edit::Append(field) => {
                let value = field.read(cx).value().trim().to_string();
                if value.is_empty() || self.engine.can_stop() {
                    self.engine
                        .report("请等当前操作完成，并填写追加内容", false);
                    return;
                }
                if generate {
                    if !self.can_generate_append() {
                        self.engine
                            .report("请连接这个面板的原模型再追加生成", false);
                        return;
                    }
                    self.history.dirty();
                    self.generate(model::Input::Prompt(value), true, win, cx);
                } else {
                    let node = Node {
                        id: String::new(),
                        parent_id: None,
                        kind: Kind::Text,
                        props: serde_json::Map::from_iter([("text".into(), json!(value))]),
                    };
                    if let Err(message) = self.engine.add_node(node) {
                        self.engine.report(message, false);
                        return;
                    }
                    self.history.dirty();
                    self.stage_scroll.scroll_to_bottom();
                    self.engine.report("已追加本地备注", true);
                }
            }
            Edit::RemoveCard(id) => {
                let id = id.clone();
                self.remove_card(&id);
            }
            Edit::RemovePanel(id, _) => self.delete_panel(id.clone(), true, win, cx),
        }
        self.close_edit();
        win.focus(&self.focus, cx);
    }

    pub(in crate::ui) fn edit_form(&self, win: &Window, cx: &Context<Self>) -> impl IntoElement {
        let edit = self.history.edit.as_ref().unwrap();
        let generate = self.can_generate_append() && matches!(edit, Edit::Append(_));
        let (title, description, action, destructive) = match edit {
            Edit::RecordSearch(_) => (
                "搜索本地记录",
                "仅搜索当前页面的记录名称和字段值。清空搜索词可查看全部，统计范围保持不变。".into(),
                "搜索",false,
            ),
            Edit::RemoveRecord(record) => (
                "删除这条本地记录？",
                format!("将永久删除记录 #{}，并重新计算相关统计。表单中的草稿会保留。",record.id),
                "确认删除",true,
            ),
            Edit::Plugin(..) => (
                "保存页面为模板插件",
                "保留页面结构、静态文字和图表数据。清空表单默认值和勾选，提交记录留在原页面。仅支持本机保存动作。".into(),
                "保存模板",
                false,
            ),
            Edit::Group(..) => (
                "新建分组",
                "当前面板会移到这个分组。同名分组将合并显示。".to_string(),
                "保存分组",
                false,
            ),
            Edit::PanelName(..) => (
                "重命名面板",
                "新名称将同步显示在历史和工作台中。".into(),
                "保存名称",
                false,
            ),
            Edit::GroupName(..) => (
                "重命名分组",
                "组内所有面板将一起更新。同名分组将合并显示。".into(),
                "保存名称",
                false,
            ),
            Edit::Dissolve(name) => (
                "解散分组？",
                format!(
                    "「{}」里的面板将移到「未分组」。所有快捷入口和数据记录都会保留。",
                    line(name, 40)
                ),
                "解散分组",
                true,
            ),
            Edit::Append(_) => {
                let title = self
                    .history
                    .current
                    .as_ref()
                    .map(|p| line(&p.title, 28))
                    .unwrap_or_default();
                let tip = if generate {
                    "备注仅保存在本机。选择「生成追加」将把本次指令发送给原模型。"
                } else {
                    "备注仅保存在本机。Ctrl + Enter 可直接追加。"
                };
                ("追加内容", format!("「{title}」\n{tip}"), "追加备注", false)
            }
            Edit::RemovePanel(_, name) => (
                "删除历史面板？",
                format!(
                    "将永久删除「{}」及其快捷入口、字段和所有数据记录。",
                    line(name, 36)
                ),
                "删除面板",
                true,
            ),
            Edit::RemoveCard(id) => (
                "删除这张卡片？",
                format!(
                    "「{}」及其子内容和专属字段会被删除。原有数据记录仍会保留。",
                    line(&self.card_label(id), 36)
                ),
                "删除卡片",
                true,
            ),
        };
        let mut form = surface()
            .id("organize-form")
            .relative()
            .track_focus(&self.modal_focus)
            .tab_stop(false)
            .focus_trap("organize-trap", &self.modal_focus)
            .occlude()
            .gap(px(15.))
            .p(px(22.))
            .rounded(px(18.))
            .w((win.viewport_size().width - px(32.)).min(px(472.)))
            .max_h(win.viewport_size().height - px(30.))
            .shadow(depth(4))
            .children(self.shell.hit_area(18.))
            .child(
                row()
                    .gap(px(9.))
                    .child(icon(
                        if destructive { "trash" } else { "notebook-pen" },
                        20.,
                        if destructive { RED } else { BLUE },
                    ))
                    .child(strong(title, 18., INK)),
            )
            .child(text(description, 13., MUTED));
        match edit {
            Edit::RecordSearch(input) => {
                form = form.child(Input::new(input).aria_label("搜索本地记录"));
            }
            Edit::Plugin(input, public) => {
                form = form
                    .child(Input::new(input).aria_label("模板名称"))
                    .child(
                        self.command(
                            row()
                                .id("share-template")
                                .gap(px(8.))
                                .cursor_pointer()
                                .child(icon(
                                    if *public { "square-check" } else { "square" },
                                    17.,
                                    if *public { BLUE } else { MUTED },
                                ))
                                .child(strong("允许 Agent 调用此模板", 13., INK)),
                            Cmd::SharePlugin,
                            cx,
                        ),
                    )
                    .child(text(
                        "开启后，模型和 Agent 可获取模板名称、标识、保存按钮标识及列名。",
                        12.,
                        MUTED,
                    ));
            }
            Edit::PanelName(_, input) => {
                form = form.child(Input::new(input).aria_label("面板名称"))
            }
            Edit::Group(_, input) | Edit::GroupName(_, input) => {
                form = form.child(Input::new(input).aria_label("分组名称"))
            }
            Edit::Append(field) => {
                form = form.child(Textarea::new(field).aria_label("追加内容").h(px(126.)))
            }
            _ => (),
        }
        let mut actions = row().gap(px(8.)).justify_end().child(self.command(
            button("discard-edit", "", "取消", Button::Plain),
            Cmd::Dismiss,
            cx,
        ));
        if generate {
            actions = actions.child(self.command(
                button("generate-append", "sparkles", "生成追加", Button::Soft),
                Cmd::GenerateAppend,
                cx,
            ));
        }
        actions = actions.child(self.command(
            button(
                "save-edit",
                if destructive { "trash" } else { "check" },
                action,
                if destructive {
                    Button::Warn
                } else {
                    Button::Primary
                },
            ),
            Cmd::SaveEdit,
            cx,
        ));
        fill_box()
            .absolute()
            .inset_0()
            .occlude()
            .when(
                self.shell.desktop.is_none() || self.history.tab.is_some(),
                |d| d.bg(rgba(0x12223e54)),
            )
            .child(form.child(actions))
    }
}
