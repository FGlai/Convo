//! Local record transfers, selection and revision-checked corrections.
use super::*;

impl View {
    /// Only a change to the saved data or view definitions requires a scan.
    /// Navigating and filtering the list must not invalidate a running scan.
    pub(super) fn refresh_records(&mut self, win: &Window, cx: &mut Context<Self>) {
        self.load_records(0, win, cx);
        let (Some(store), Some(id)) = (&self.history.store, self.history.id()) else {
            return;
        };
        let plan = convo::analysis::Plan::new(&self.engine.stream.forest);
        let panel = id.to_owned();
        self.history.analysis_seq += 1;
        let seq = self.history.analysis_seq;
        if plan.is_empty() {
            self.history.analysis = Default::default();
            return;
        }
        let receiver = store.form_rows(panel, plan);
        let revision = self.engine.revision;
        cx.spawn_in(win, async move |view, cx| {
            let result = receiver.recv().await;
            let _ = view.update_in(cx, |view, win, cx| {
                if view.history.analysis_seq != seq || view.engine.revision != revision {
                    return;
                }
                match result {
                    Ok(data) => view.history.analysis = data,
                    Err(_) => {
                        view.history.analysis = Default::default();
                        view.toast("读取本地统计失败，请重新打开页面", false, win, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::ui) fn find_records(
        &mut self,
        query: String,
        win: &Window,
        cx: &mut Context<Self>,
    ) {
        self.history.record_query = query;
        self.load_records(0, win, cx);
    }

    pub(in crate::ui) fn load_records(
        &mut self,
        page: usize,
        win: &Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(store), Some(id)) = (&self.history.store, self.history.id()) else {
            return;
        };
        let receiver = store.search_records(
            id.into(),
            self.history.record_query.clone(),
            page * RECORDS_PER_PAGE,
            RECORDS_PER_PAGE,
        );
        self.history.records_seq += 1;
        self.history.selected = None;
        let seq = self.history.records_seq;
        let revision = self.engine.revision;
        cx.spawn_in(win, async move |view, cx| {
            let result = receiver.recv().await;
            let _ = view.update_in(cx, |view, win, cx| {
                if view.history.records_seq != seq || view.engine.revision != revision {
                    return;
                }
                if let Ok(result) = result {
                    if result.items.is_empty() && page > 0 {
                        view.load_records(0, win, cx);
                        return;
                    }
                    view.history.records = result.items;
                    view.history.selected = None;
                    view.history.record_page = page;
                    view.history.records_more = result.more;
                    cx.notify();
                } else {
                    view.toast("读取本地记录失败，请重试", false, win, cx);
                }
            });
        })
        .detach();
    }

    pub(in crate::ui) fn discard_correction(&mut self) {
        self.history.replacing = None;
    }

    pub(in crate::ui) fn update_record(&mut self, win: &mut Window, cx: &mut Context<Self>) {
        let Some(selection) = &self.history.selected else {
            return;
        };
        let Some(button) = selection.record.source.as_deref() else {
            return;
        };
        if self.engine.can_stop() || !selection.filled || !self.is_form(button) {
            self.toast("请先回填原表单，再修改和更新", false, win, cx);
            return;
        }
        let expected = selection.record.clone();
        if let Err(message) = self.engine.action(button) {
            self.toast(message, false, win, cx);
            return;
        }
        if let Some(request) = &mut self.engine.confirmation {
            request.confirm = format!("更新本机记录 #{}？将替换原值，不新增记录。", expected.id);
            self.history.replacing = Some((request.request_id, expected));
            win.focus(&self.modal_focus, cx);
        }
    }

    fn is_form(&self, id: &str) -> bool {
        self.engine.stream.forest.nodes.get(id).is_some_and(|node| {
            node.kind == Kind::Button && node.text("actionId") == convo::actions::SAVE_LOCAL_FORM
        })
    }

    pub(in crate::ui) fn export_records(&mut self, win: &Window, cx: &mut Context<Self>) {
        let Some(source) = self
            .history
            .selected
            .as_ref()
            .and_then(|s| s.record.source.clone())
            .filter(|id| self.is_form(id))
        else {
            return;
        };
        let Some(panel) = self.history.id().map(str::to_owned) else {
            return;
        };
        let directory = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("导出此表单全部已存记录到 CSV，请选择可信文件夹".into()),
        });
        cx.spawn_in(win, async move |view, cx| {
            let Ok(Ok(Some(paths))) = directory.await else {
                return;
            };
            let Some(dir) = paths.first() else { return };
            let name = format!(
                "Convo-{}.csv",
                jiff::ZonedDateTime::now().strftime("%Y%m%d-%H%M%S")
            );
            let Ok(Some(receiver)) = view.update_in(cx, |view, _, _| {
                if view.history.id() != Some(panel.as_str()) {
                    return None;
                }
                view.history
                    .store
                    .as_ref()
                    .map(|store| store.export_csv(panel, source, dir.join(&name)))
            }) else {
                return;
            };
            let result = receiver
                .recv()
                .await
                .unwrap_or_else(|_| Err("无法读取本机记录".into()));
            let _ = view.update_in(cx, |view, win, cx| {
                match result {
                    Ok(count) => {
                        view.toast(format!("已导出 {count} 条表单记录 · {name}"), true, win, cx)
                    }
                    Err(message) => view.toast(message, false, win, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn remove_record(
        &mut self,
        record: storage::RecordContent,
        win: &Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(store), Some(id)) = (&self.history.store, self.history.id()) else {
            return;
        };
        let reply = store.delete_record(id.to_owned(), record);
        let revision = self.engine.revision;
        cx.spawn_in(win, async move |view, cx| {
            let result = reply.recv().await;
            let _ = view.update_in(cx, |view, win, cx| {
                if view.engine.revision != revision {
                    return;
                }
                let (message, ok) = match result {
                    Ok(true) => ("已删除这条记录，当前表单保持不变", true),
                    Ok(false) => ("记录已变化，请重新查看后再删除", false),
                    Err(_) => ("删除失败，请重试", false),
                };
                view.refresh_records(win, cx);
                view.toast(message, ok, win, cx);
                cx.notify();
            });
        })
        .detach();
    }
    pub(in crate::ui) fn save_record(&mut self, win: &Window, cx: &mut Context<Self>) {
        if self.engine.can_stop() || self.engine.stream.model.0.is_empty() {
            self.toast("请在生成完成后保存含有字段的面板", false, win, cx);
            return;
        }
        self.save_record_fields(
            "手动保存".into(),
            self.engine.stream.model.clone(),
            None,
            win,
            cx,
        );
    }

    pub(in crate::ui) fn save_form_submission(
        &mut self,
        request: &convo::actions::Request,
        win: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(node) = self.engine.stream.forest.nodes.get(&request.node_id) else {
            self.engine.finish_local_form(request.request_id, false);
            self.toast("表单已移除，无法保存记录", false, win, cx);
            return;
        };
        self.save_record_fields(
            line(node.text("label"), 28),
            request.local_form_fields(node),
            Some(request),
            win,
            cx,
        );
    }

    fn save_record_fields(
        &mut self,
        label: String,
        fields: convo::protocol::Model,
        local_request: Option<&convo::actions::Request>,
        win: &Window,
        cx: &mut Context<Self>,
    ) {
        let request_id = local_request.map(|request| request.request_id);
        let correction = self
            .history
            .replacing
            .take()
            .filter(|(id, _)| Some(*id) == request_id);
        let replacing = correction.is_some();
        let receiver = match (&self.history.store, self.history.id()) {
            (Some(store), Some(id)) if !fields.0.is_empty() => {
                if let Some(request) = local_request {
                    let stream = &self.engine.stream;
                    let clear = request
                        .reset_after_save(&stream.forest, &stream.model)
                        .0
                        .into_iter()
                        .map(|(path, _)| path)
                        .collect();
                    store.commit_form(
                        id.into(),
                        request.node_id.clone(),
                        label,
                        fields,
                        correction.map(|(_, expected)| expected),
                        clear,
                    )
                } else {
                    store.save_record(id.into(), label, fields)
                }
            }
            _ => {
                if let Some(id) = request_id {
                    self.engine.finish_local_form(id, false);
                }
                self.toast("没有可保存的字段，或本地记录不可用", false, win, cx);
                return;
            }
        };
        let revision = self.engine.revision;
        cx.spawn_in(win, async move |view, cx| {
            let result = receiver.recv().await;
            let saved = matches!(result, Ok(true));
            let _ = view.update_in(cx, |view, win, cx| {
                if view.engine.revision != revision
                    || request_id.is_some_and(|id| !view.engine.finish_local_form(id, saved))
                {
                    return;
                }
                if saved {
                    if request_id.is_some()
                        && let Some(request) = &view.engine.last_request
                    {
                        let stream = &view.engine.stream;
                        let resets = request.reset_after_save(&stream.forest, &stream.model);
                        if !resets.0.is_empty() {
                            for (key, value) in resets.0 {
                                // The worker cleared only unchanged overrides
                                // in the same transaction as the submission.
                                view.engine.stream.model.set(&key, value);
                            }
                            view.inputs.clear();
                        }
                    }
                    view.refresh_records(win, cx);
                    view.log_scroll.set_offset(Point::default());
                    view.toast(
                        if view.history.temporary() {
                            "仅临时保存，退出前请备份历史库"
                        } else if replacing {
                            "已更新原记录"
                        } else {
                            "已保存当前字段，可随时回填"
                        },
                        !view.history.temporary(),
                        win,
                        cx,
                    );
                } else if matches!(result, Ok(false)) {
                    view.refresh_records(win, cx);
                    view.toast("记录或表单已变化，请重新回填后再更新", false, win, cx);
                } else {
                    view.toast("保存记录失败，请重试", false, win, cx);
                }
                view.after_change(win, cx);
            });
        })
        .detach();
    }

    pub(in crate::ui) fn data_value(&self) -> Value {
        self.history
            .selected
            .as_ref()
            .map(|selection| selection.details.clone())
            .unwrap_or_else(|| {
                let stream = &self.engine.stream;
                Value::Object(convo::actions::display_fields(
                    &stream.forest,
                    &stream.model,
                ))
            })
    }

    pub(in crate::ui) fn read_record(
        &mut self,
        record: i64,
        fill: bool,
        win: &Window,
        cx: &mut Context<Self>,
    ) {
        if !fill
            && self
                .history
                .selected
                .as_ref()
                .is_some_and(|s| s.record.id == record)
        {
            self.history.selected = None;
            self.history.change += 1;
            return;
        }
        if fill && self.engine.can_stop() {
            self.toast("请等待当前操作完成后再回填", false, win, cx);
            return;
        }
        let (Some(store), Some(id)) = (&self.history.store, self.history.id()) else {
            return;
        };
        let receiver = store.record(id.into(), record);
        let seq = self.history.records_seq;
        self.history.change += 1;
        let ticket = self.history.change;
        cx.spawn_in(win, async move |view, cx| {
            let result = receiver.recv().await;
            let _ = view.update_in(cx, |view, win, cx| {
                if view.history.change != ticket
                    || view.history.records_seq != seq
                    || view.modal_open()
                    || (fill && view.engine.can_stop())
                {
                    return;
                }
                let Ok(data) = result else {
                    view.load_records(view.history.record_page, win, cx);
                    view.toast("记录已变化，请重新选择", false, win, cx);
                    return;
                };
                let fields =
                    convo::actions::display_fields(&view.engine.stream.forest, &data.fields);
                let details = if data.results.is_null() {
                    Value::Object(fields)
                } else {
                    json!({"结果":data.results,"字段":fields})
                };
                view.history.selected = Some(Selection {
                    record: data.clone(),
                    details,
                    filled: fill,
                });
                view.log_scroll.set_offset(Point::default());
                if !fill {
                    cx.notify();
                    return;
                }
                if data.source.is_none() {
                    view.history.selected = None;
                }
                let mut count = 0;
                for (key, value) in data.fields.0 {
                    if view.engine.stream.model.0.contains_key(&key)
                        && view.engine.stream.model.get(&key) != &value
                    {
                        view.set_field(&key, value);
                        count += 1;
                    }
                }
                view.inputs.clear();
                view.toast(
                    if count > 0 {
                        format!("已回填 {count} 个字段，未提交")
                    } else {
                        "当前字段与记录一致".into()
                    },
                    true,
                    win,
                    cx,
                );
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::ui) fn records_view(&self, cx: &Context<Self>) -> Div {
        let page = self.history.record_page;
        let ready = self.history.current.is_some()
            && !self.engine.can_stop()
            && !self.engine.stream.model.0.is_empty();
        let save = button("save-record", "database", "草稿快照", Button::DarkOn)
            .px(px(10.))
            .h(px(30.));
        let mut head = row()
            .gap(px(6.))
            .child(if self.history.temporary() {
                strong("临时记录", 13., 0xffc180)
            } else {
                strong("本地记录", 13., 0xe0eafc)
            })
            .child(if ready {
                self.command(
                    self.hint(save, "保存当前页所有字段以便回填，快照不计入表单统计"),
                    Cmd::SaveRecord,
                    cx,
                )
            } else {
                save.opacity(0.45).cursor_default()
            })
            .child(self.command(
                self.hint(
                    button("search-records", "search", "", Button::Dark).size(px(28.)),
                    "搜索本页全部本地记录，包括未显示的字段",
                ),
                Cmd::SearchRecords,
                cx,
            ))
            .child(gap());
        if page > 0 || self.history.records_more {
            for (next, enabled) in [(false, page > 0), (true, self.history.records_more)] {
                if next {
                    head = head.child(text((page + 1).to_string(), 12., CODE_MUTE))
                }
                let btn = button(
                    if next { "older-data" } else { "newer-data" },
                    if next {
                        "chevron-right"
                    } else {
                        "chevron-left"
                    },
                    "",
                    Button::Dark,
                )
                .size(px(26.));
                head = head.child(if enabled {
                    self.command(
                        btn,
                        Cmd::RecordPage(if next { page + 1 } else { page - 1 }),
                        cx,
                    )
                } else {
                    btn.opacity(0.3).cursor_default()
                });
            }
        }
        let mut section = column()
            .flex_shrink_0()
            .w_full()
            .gap(px(7.))
            .px(px(15.))
            .py(px(12.))
            .border_b_1()
            .border_color(rgb(NIGHT_EDGE))
            .child(head);
        if !self.history.record_query.is_empty() {
            section = section.child(
                row()
                    .gap(px(8.))
                    .child(
                        text(
                            format!("包含「{}」", self.history.record_query),
                            12.,
                            0x98bcff,
                        )
                        .truncate()
                        .flex_1(),
                    )
                    .child(self.command(
                        button("unfilter-records", "x", "清除", Button::Dark).h(px(26.)),
                        Cmd::ClearRecordSearch,
                        cx,
                    )),
            );
        }
        if self.history.records.is_empty() {
            section = section.child(text(
                if self.history.store.is_none() {
                    "无法访问本地数据库"
                } else if !self.history.record_query.is_empty() {
                    "没有匹配的记录。筛选不会影响统计结果。"
                } else if self.engine.stream.model.0.is_empty() {
                    "面板含有表单字段时，可在这里保存和回填。"
                } else {
                    "草稿自动保存。保存一份记录后，可随时回填。"
                },
                12.,
                CODE_MUTE,
            ));
        }
        for record in &self.history.records {
            let reading = self
                .history
                .selected
                .as_ref()
                .is_some_and(|s| s.record.id == record.id);
            let show = button(
                ("read-record", record.id as usize),
                "",
                if reading { "返回" } else { "查看" },
                if reading {
                    Button::DarkOn
                } else {
                    Button::Dark
                },
            )
            .px(px(6.))
            .h(px(30.))
            .text_size(px(12.));
            let control = button(
                ("fill-record", record.id as usize),
                "rotate-ccw",
                "回填",
                Button::DarkOn,
            )
            .px(px(8.))
            .h(px(30.))
            .text_size(px(12.));
            section = section.child(
                row()
                    .gap(px(8.))
                    .py(px(3.))
                    .child(
                        column()
                            .flex_1()
                            .child(
                                strong(format!("{}　{}", record.label, record.time), 12., 0xcdddf5)
                                    .truncate(),
                            )
                            .child(text(record.preview.clone(), 12., CODE_MUTE).truncate()),
                    )
                    .child(self.command(
                        self.hint(show, "查看这次的字段和结果，不更改草稿"),
                        Cmd::ReadRecord(record.id),
                        cx,
                    ))
                    .child(self.command(
                        self.hint(control, "仅回填当前表单已有字段，不发送数据"),
                        Cmd::FillRecord(record.id),
                        cx,
                    )),
            );
        }
        let Some(selection) = &self.history.selected else {
            return section.child(strong("当前字段", 12., 0x98bcff).mt(px(4.)));
        };
        let mut actions = row().gap(px(6.)).child(
            strong(format!("原记录 #{}", selection.record.id), 12., 0x98bcff)
                .truncate()
                .flex_1(),
        );
        if selection
            .record
            .source
            .as_deref()
            .is_some_and(|id| self.is_form(id))
            && ready
        {
            actions = actions.child(
                self.command(
                    self.hint(
                        button("export-records", "arrow-down", "CSV", Button::Dark)
                            .px(px(6.))
                            .h(px(28.))
                            .text_size(px(12.)),
                        "导出同一保存按钮下的全部记录，按当前列名排列，忽略搜索筛选",
                    ),
                    Cmd::ExportRecords,
                    cx,
                ),
            );
            if selection.filled {
                actions = actions.child(
                    self.command(
                        button("update-record", "check", "更新原记录", Button::DarkOn)
                            .px(px(7.))
                            .h(px(28.))
                            .text_size(px(12.)),
                        Cmd::UpdateRecord,
                        cx,
                    ),
                );
            } else {
                actions = actions.child(text("回填后可更新", 12., CODE_MUTE));
            }
        }
        section.child(
            actions.child(
                self.command(
                    button("delete-record", "trash", "删除", Button::Dark)
                        .px(px(6.))
                        .h(px(28.))
                        .text_size(px(12.)),
                    Cmd::DeleteRecord,
                    cx,
                ),
            ),
        )
    }
}
