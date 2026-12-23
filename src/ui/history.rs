//! Local history is keyed by the engine revision, never by a provider name,
//! node count or a process id. Only the visible page of summaries is resident.
use super::*;
use convo::stream::Stream;
use std::collections::HashSet;
mod organizer;
mod records;
pub(super) use organizer::Tab;

mod shelf;
pub(super) use shelf::Mode;
mod tabs;
pub(super) use tabs::Tabs;

const RECORDS_PER_PAGE: usize = 3;

struct Current {
    id: String,
    source: String,
    saved_lines: u64,
    restored: bool,
    title: String,
}

struct Selection {
    record: storage::RecordContent,
    details: Value,
    filled: bool,
}

#[derive(Default)]
pub(super) struct History {
    pub(super) store: Option<storage::Store>,
    pub(super) layout: storage::CanvasLayout,
    pub(super) tab: Option<Tab>,
    edit: Option<organizer::Edit>,
    groups: Vec<(String, usize)>,
    deleting_now: Option<String>,
    dirty: bool,
    save_seq: u64,
    current: Option<Current>,
    revision: u64,
    pub(super) change: u64,
    pending_record: Option<String>,
    pub(super) cards: Vec<storage::Summary>,
    page: usize,
    more: bool,
    capacity: usize,
    list_seq: u64,
    records: Vec<storage::Record>,
    pub(super) analysis: convo::analysis::Records,
    selected: Option<Selection>,
    replacing: Option<(u64, storage::RecordContent)>,
    record_query: String,
    analysis_seq: u64,
    record_page: usize,
    records_more: bool,
    records_seq: u64,
    shelf: shelf::Preferences,
    shelf_changed: bool,
    pub(super) workbench: Vec<storage::Summary>,
    catalog: organizer::Catalog,
    workbench_seq: u64,
    pub(super) deleting: Option<String>,
}

impl History {
    pub(super) fn temporary(&self) -> bool {
        self.store.as_ref().is_none_or(storage::Store::temporary)
    }
    pub(super) fn id(&self) -> Option<&str> {
        self.current.as_ref().map(|p| p.id.as_str())
    }

    pub(super) fn dirty(&mut self) {
        self.change += 1;
        self.dirty = true;
    }

    pub(super) fn clean_layout(&mut self, stream: &Stream) {
        let exists = |id: &String| stream.forest.nodes.contains_key(id);
        self.layout.hidden.retain(exists);
        self.layout.folded.retain(|id, _| exists(id));
        let mut seen = HashSet::new();
        self.layout.floating.retain(|p| {
            exists(&p.id) && p.x.is_finite() && p.y.is_finite() && seen.insert(p.id.clone())
        });
    }

    fn reset(&mut self, revision: u64) {
        self.revision = revision;
        self.current = None;
        self.change += 1;
        self.pending_record = None;
        self.layout = storage::CanvasLayout::default();
        self.dirty = false;
        self.edit = None;
        self.deleting = None;
        self.records.clear();
        self.analysis = Default::default();
        self.analysis_seq += 1;
        self.record_query.clear();
        self.replacing = None;
        self.selected = None;
        self.record_page = 0;
        self.records_more = false;
        self.records_seq += 1;
        self.tab = None;
    }
}

fn line(value: &str, limit: usize) -> String {
    value
        .trim()
        .chars()
        .take(limit)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

fn describe(engine: &Engine) -> (String, String) {
    let stream = &engine.stream;
    let heading = stream
        .forest
        .iter()
        .find(|node| node.kind == Kind::Text && node.text("variant") == "h1")
        .map(|node| node.text("text"));
    let card = stream
        .forest
        .iter()
        .find(|node| node.kind == Kind::Card && !node.text("title").trim().is_empty());
    let caption = |node: &Node| {
        ["message", "text", "title", "label", "name", "subtitle"]
            .into_iter()
            .find(|key| !node.text(key).trim().is_empty())
    };
    let title = heading
        .filter(|text| !text.trim().is_empty())
        .or_else(|| card.map(|node| node.text("title")))
        .or_else(|| {
            stream
                .forest
                .iter()
                .find_map(|node| caption(node).map(|key| node.text(key)))
        })
        .unwrap_or(&engine.title);
    let preview = engine
        .response_error
        .as_deref()
        .filter(|_| engine.state == State::Done)
        .or_else(|| stream.last_prose())
        .filter(|text| *text != title && !text.trim().is_empty())
        .or_else(|| {
            card.map(|node| node.text("subtitle"))
                .filter(|text| !text.trim().is_empty())
        })
        .or_else(|| {
            stream
                .forest
                .iter()
                .rev()
                .filter_map(|node| caption(node).map(|key| node.text(key)))
                .find(|text| *text != title)
        })
        .unwrap_or("点击打开面板");
    (line(title, 80), line(preview, 160))
}

impl View {
    pub(super) fn backup(&mut self, win: &Window, cx: &mut Context<Self>) {
        let directory = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("选择保存本地历史库备份的文件夹".into()),
        });
        cx.spawn_in(win, async move |view, cx| {
            let Ok(Ok(Some(paths))) = directory.await else {
                return;
            };
            let Some(dir) = paths.first() else { return };
            let name = format!(
                "Convo-{}.sqlite3",
                jiff::ZonedDateTime::now().strftime("%Y%m%d-%H%M%S")
            );
            let Ok(Some(receiver)) = view.update_in(cx, |view, win, cx| {
                view.update_history(win, cx);
                view.history
                    .store
                    .as_ref()
                    .map(|store| store.backup(dir.join(&name)))
            }) else {
                return;
            };
            let result = receiver
                .recv()
                .await
                .unwrap_or_else(|_| Err("无法读取本地历史库".to_owned()));
            let _ = view.update_in(cx, |view, win, cx| {
                match result {
                    Ok(()) => view.toast(format!("历史库已备份并通过校验 · {name}"), true, win, cx),
                    Err(error) => view.toast(error, false, win, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn start_history(&mut self, win: &Window, cx: &mut Context<Self>) {
        let Ok(store) = storage::Store::open() else {
            self.toast("无法启动历史存储，本次编辑不会保存", false, win, cx);
            return;
        };
        let warnings = store.warnings.clone();
        cx.spawn_in(win, async move |view, cx| {
            while let Ok(message) = warnings.recv().await {
                if view
                    .update_in(cx, |view, win, cx| {
                        view.toast(message, false, win, cx);
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        self.history.store = Some(store);
        self.load_background(win, cx);
        self.load_shelf(win, cx);
        self.load_workbench(win, cx);
        self.load_history(0, win, cx);
    }

    pub(super) fn load_history(&mut self, page: usize, win: &Window, cx: &mut Context<Self>) {
        if self.engine.owner == Owner::Mcp {
            return;
        }
        let Some(store) = self.history.store.as_ref() else {
            return;
        };
        let limit = self.shelf_layout(win).capacity;
        self.history.capacity = limit;
        self.history.list_seq += 1;
        let seq = self.history.list_seq;
        let receiver = store.list(page * limit, limit);
        if self.history.tab == Some(Tab::History) {
            self.browse(self.history.catalog.page, win, cx);
        }
        cx.spawn_in(win, async move |view, cx| {
            if let Ok(result) = receiver.recv().await {
                let _ = view.update_in(cx, |view, win, cx| {
                    if seq != view.history.list_seq {
                        return;
                    }
                    if result.items.is_empty() && page > 0 {
                        view.load_history(page - 1, win, cx);
                        return;
                    }
                    view.history.cards = result.items;
                    view.history.more = result.more;
                    view.history.page = page;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn load_workbench(&mut self, win: &Window, cx: &mut Context<Self>) {
        if self.engine.owner == Owner::Mcp {
            return;
        }
        let Some(store) = self.history.store.as_ref() else {
            return;
        };
        self.history.workbench_seq += 1;
        let seq = self.history.workbench_seq;
        let receiver = store.workbench();
        let groups = store.groups();
        cx.spawn_in(win, async move |view, cx| {
            if let (Ok(items), Ok(groups)) = (receiver.recv().await, groups.recv().await) {
                let _ =
                    view.update_in(cx, |view, win, cx| {
                        if view.history.workbench_seq == seq {
                            view.history.workbench = items;
                            view.history.groups = groups;
                            if view.history.catalog.filter.as_ref().is_some_and(|name| {
                                !view.history.groups.iter().any(|g| &g.0 == name)
                            }) {
                                view.history.catalog.filter = None;
                                view.history.catalog.page = 0;
                                view.browse(0, win, cx);
                            }
                            cx.notify();
                        }
                    });
            }
        })
        .detach();
    }

    pub(super) fn fit_history(&mut self, win: &Window, cx: &mut Context<Self>) {
        let capacity = self.shelf_layout(win).capacity;
        if self.history.capacity != capacity
            && self.engine.owner != Owner::Mcp
            && self.history.store.is_some()
        {
            let offset = self.history.page * self.history.capacity;
            self.load_history(offset / capacity, win, cx);
        }
    }

    fn panel_source(&self) -> String {
        if self.engine.owner == Owner::Mcp {
            return "mcp".into();
        }
        if self.weather.is_some() {
            return "weather".into();
        }
        if let Some(config) = &self.config {
            config.history_source()
        } else if self.local_plugin_page() {
            "local".into()
        } else {
            "demo".into()
        }
    }

    /// Accept a model on a locally authored tool without treating existing
    /// remote actions, sample scenes or a file as a trusted plugin.
    fn local_plugin_page(&self) -> bool {
        let forest = &self.engine.stream.forest;
        self.file_text.is_none()
            && self.engine.scene.is_none()
            && forest
                .iter()
                .any(|n| n.parent_id.is_none() && !n.text("templateSource").is_empty())
            && forest
                .iter()
                .all(|n| matches!(n.text("actionId"), "" | convo::actions::SAVE_LOCAL_FORM))
    }

    pub(super) fn can_connect_tool(&self) -> bool {
        self.weather.is_none()
            && self.engine.owner != Owner::Mcp
            && self
                .history
                .current
                .as_ref()
                .is_some_and(|panel| panel.source == "local")
            && self.local_plugin_page()
    }

    pub(super) fn reconnecting_page(&self, provider: &Provider) -> bool {
        self.weather.is_none()
            && self.engine.owner != Owner::Mcp
            && self
                .history
                .current
                .as_ref()
                .is_some_and(|panel| panel.source == provider.history_source())
    }

    pub(super) fn can_continue_model(&self) -> bool {
        self.engine.owner == Owner::Model
            && self.weather.is_none()
            && self.history.current.as_ref().is_none_or(|panel| {
                !panel.restored || panel.source == "local" || panel.source == self.panel_source()
            })
    }

    pub(super) fn can_attach_form(&self) -> bool {
        self.can_continue_model()
            && self.history.current.as_ref().is_some_and(|p| p.restored)
            && self.has_local_form()
    }

    pub(super) fn can_attach_outline(&self) -> bool {
        self.can_continue_model()
            && self
                .history
                .current
                .as_ref()
                .is_some_and(|panel| panel.restored)
            && !self.engine.stream.forest.nodes.is_empty()
    }

    pub(super) fn bind_tool_provider(&mut self) {
        if let Some(current) = &mut self.history.current
            && current.source == "local"
            && let Some(config) = &self.config
        {
            current.source = config.history_source();
            self.history.dirty();
        }
    }

    pub(super) fn open_tool(&mut self, name: &str, win: &mut Window, cx: &mut Context<Self>) {
        if self.engine.owner == Owner::Mcp || self.engine.saving_locally() {
            return;
        }
        let Some(plugin) = self.library.plugins.by_name(name) else {
            self.toast("未找到这个本机工具", false, win, cx);
            return;
        };
        let Some(store) = &self.history.store else {
            self.toast(
                "无法访问本地历史库，可用「使用模板」插入副本",
                false,
                win,
                cx,
            );
            return;
        };
        let reply = store.open_tool(plugin);
        self.history.change += 1;
        let ticket = self.history.change;
        cx.spawn_in(win, async move |view, cx| {
            let result = reply.recv().await;
            let _ = view.update_in(cx, |view, win, cx| {
                if view.history.change != ticket
                    || view.modal_open()
                    || view.engine.saving_locally()
                {
                    return;
                }
                match result {
                    Ok(id) => {
                        view.load_history(0, win, cx);
                        view.restore_panel(id, false, win, cx);
                    }
                    Err(_) => view.toast("本机工具加载失败，已保留原页面", false, win, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A restored form never implicitly submits to whichever provider happened
    /// to be active in this process. Local controls and explicitly confirmed
    /// weather/tool actions remain independent of a model connection.
    pub(super) fn can_submit_panel(&self, id: &str) -> bool {
        let Some(panel) = &self.history.current else {
            return true;
        };
        if !panel.restored {
            return true;
        }
        let Some(node) = self.engine.stream.forest.nodes.get(id) else {
            return false;
        };
        let action = node.text("actionId");
        action == "stats_weather"
            || action == convo::actions::SAVE_LOCAL_FORM
            || action.starts_with("mcp:")
            || (panel.source == "local" && self.config.is_none())
            || (panel.source != "mcp" && panel.source == self.panel_source())
    }

    pub(super) fn set_field(&mut self, key: &str, value: Value) {
        if self.engine.stream.model.get(key) == &value {
            return;
        }
        self.engine.stream.model.set(key, value.clone());
        self.history.change += 1;
        if let (Some(store), Some(id)) = (&self.history.store, self.history.id()) {
            store.edit(id, key, value);
        }
    }

    /// One submission and its eventual response are distinct points in time.
    /// Save the input before any action can clear or transform its fields.
    pub(super) fn record_submission(&mut self, win: &Window, cx: &mut Context<Self>) {
        let Some(request) = &self.engine.busy else {
            return;
        };
        let Some(current) = &self.history.current else {
            return;
        };
        let label = self
            .engine
            .stream
            .forest
            .nodes
            .get(&request.node_id)
            .map(|node| line(node.text("label"), 28))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| line(&request.action_id, 28));
        if let Some(store) = &self.history.store {
            if !self.engine.stream.model.0.is_empty() {
                store.save_record(
                    current.id.clone(),
                    format!("提交 · {label}"),
                    self.engine.stream.model.clone(),
                );
            }
            self.history.pending_record = Some(format!("结果 · {label}"));
            self.load_records(0, win, cx);
        }
    }

    /// Save only at a stable boundary. Typing goes through set_field, which
    /// never serializes the whole canvas on each keystroke.
    fn save_current_panel(&mut self) -> Option<async_channel::Receiver<()>> {
        if self.history.revision != self.engine.revision {
            self.desktop.card_drag = None;
            self.history.reset(self.engine.revision);
            self.desktop.minimized = false;
        }
        if self.engine.can_stop()
            || (self.history.deleting_now.is_some()
                && self.history.id() == self.history.deleting_now.as_deref())
        {
            return None;
        }
        let record = self
            .history
            .pending_record
            .take()
            .filter(|_| self.engine.state == State::Done);
        let lines = self.engine.stream.trace.received;
        self.history.store.as_ref()?;
        if (lines == 0 && self.history.current.is_none())
            || (record.is_none()
                && !self.history.dirty
                && self
                    .history
                    .current
                    .as_ref()
                    .is_some_and(|p| p.saved_lines == lines))
        {
            return None;
        }
        let ndjson = self.engine.stream.forest.snapshot();
        if ndjson.is_empty() && !self.history.dirty {
            return None;
        }
        self.history.clean_layout(&self.engine.stream);
        let (title, mut preview) = describe(&self.engine);
        if self.history.current.is_none() {
            self.history.current = Some(Current {
                id: uuid::Uuid::new_v4().to_string(),
                source: self.panel_source(),
                saved_lines: 0,
                restored: false,
                title: title.clone(),
            });
        }
        if ndjson.is_empty() {
            preview = "空面板 · 可追加内容".into();
        }
        let current = self.history.current.as_mut().unwrap();
        let snapshot = storage::Panel {
            id: current.id.clone(),
            title: current.title.clone(),
            layout: self.history.layout.clone(),
            preview,
            ndjson,
            source: current.source.clone(),
            scene: self
                .engine
                .scene
                .and_then(|i| SCENES.get(i))
                .map(|scene| scene.id.clone()),
            fields: self.engine.stream.model.clone(),
        };
        let result = record.map(|label| (label, self.engine.stream.action_results()));
        let saved = self.history.store.as_ref()?.save(snapshot, result);
        current.saved_lines = lines;
        self.history.dirty = false;
        self.history.save_seq += 1;
        Some(saved)
    }

    pub(super) fn save_layout(&mut self, win: &Window, cx: &mut Context<Self>) {
        self.history.change += 1;
        let h = &self.history;
        let (Some(store), Some(id)) = (&h.store, h.id()) else {
            return;
        };
        let revision = self.engine.revision;
        let reply = store.save_layout(id.to_owned(), h.layout.clone());
        cx.spawn_in(win, async move |view, cx| {
            if reply.recv().await.is_err() {
                let _ = view.update(cx, |view, _| {
                    if view.engine.revision == revision {
                        view.history.dirty();
                    }
                });
            }
        })
        .detach();
    }

    pub(super) fn update_history(&mut self, win: &Window, cx: &mut Context<Self>) {
        if let Some(saved) = self.save_current_panel() {
            let revision = self.engine.revision;
            let seq = self.history.save_seq;
            cx.spawn_in(win, async move |view, cx| {
                if saved.recv().await.is_err() {
                    let _ = view.update(cx, |view, _| {
                        // A failed commit must not suppress the next save.
                        if revision == view.engine.revision && view.history.save_seq == seq {
                            view.history.dirty = true;
                        }
                    });
                }
            })
            .detach();
            self.load_history(0, win, cx);
            self.load_workbench(win, cx);
            self.refresh_records(win, cx);
        }
    }

    pub(super) fn restore_panel(
        &mut self,
        id: String,
        append: bool,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.engine.owner == Owner::Mcp || self.history.deleting_now.as_ref() == Some(&id) {
            return;
        }
        self.history.tab = None;
        self.desktop.collapsed = false;
        self.log_only = false;
        if self.history.id() == Some(&id) {
            self.history.change += 1;
            self.desktop.minimized = false;
            if append {
                self.open_append(win, cx);
            } else {
                win.focus(&self.prompt.focus_handle(cx), cx);
            }
            return;
        }
        if !self.can_switch_tab(win, cx) {
            return;
        }
        if self.existing_tab(&id, win, cx) {
            if append {
                self.open_append(win, cx);
            }
            return;
        }
        let Some(store) = &self.history.store else {
            return;
        };
        let receiver = store.load(id);
        self.history.change += 1;
        let ticket = self.history.change;
        cx.spawn_in(win, async move |view, cx| {
            let Ok(panel) = receiver.recv().await else {
                return;
            };
            let prepared = cx
                .background_executor()
                .spawn(async move {
                    Stream::from_snapshot(&panel.ndjson, panel.fields).map(|stream| {
                        (
                            panel.id,
                            panel.title,
                            panel.source,
                            panel.scene,
                            stream,
                            panel.layout,
                        )
                    })
                })
                .await;
            let _ = view.update_in(cx, |view, win, cx| {
                if view.history.change != ticket
                    || view.modal_open()
                    || view.engine.can_stop()
                    || view.history.deleting_now.is_some()
                {
                    return;
                }
                let (id, title, source, scene, stream, layout) = match prepared {
                    Ok(data) => data,
                    Err(message) => {
                        view.toast(message, false, win, cx);
                        cx.notify();
                        return;
                    }
                };
                view.open_history_tab(win, cx);
                view.update_history(win, cx);
                view.file_text = None;
                view.dialog.clear();
                view.cli_session = None;
                view.conversation.clear();
                view.weather = None;
                // Demo actions have a local handler. Retain the previously
                // selected provider in the connection form for later use.
                if source == "demo" && view.config.is_some() {
                    view.remember_provider();
                    view.config = None;
                    view.prompt
                        .update(cx, |field, cx| field.set_placeholder(LOCAL_HINT, win, cx));
                }
                let owner = if view.config.is_some() {
                    Owner::Model
                } else {
                    Owner::Demo
                };
                if source == "weather"
                    && let Some(action) = stream.forest.nodes.get("weather-action")
                {
                    let props = stream.model.resolve(action);
                    view.weather = Some(weather::Query {
                        city: props
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .into(),
                        period: props
                            .get("period")
                            .and_then(Value::as_str)
                            .unwrap_or("本月")
                            .into(),
                    });
                }
                let saved_lines = stream.trace.received;
                view.engine
                    .restore_snapshot(title.clone(), stream, owner, scene.as_deref());
                view.history.reset(view.engine.revision);
                view.history.layout = layout;
                view.history.clean_layout(&view.engine.stream);
                view.history.current = Some(Current {
                    id,
                    title,
                    source,
                    saved_lines,
                    restored: true,
                });
                view.desktop.card_drag = None;
                view.desktop.collapsed = false;
                view.desktop.minimized = false;
                view.desktop.inspector = false;
                view.inspector = Inspect::Text;
                win.focus(&view.prompt.focus_handle(cx), cx);
                view.after_change(win, cx);
                if view.has_local_form() {
                    view.inspector = Inspect::Data;
                }
                view.refresh_records(win, cx);
                if append {
                    view.open_append(win, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn delete_panel(
        &mut self,
        id: String,
        confirmed: bool,
        win: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.history.deleting_now.is_some() {
            return;
        }
        if !confirmed && self.history.deleting.as_ref() != Some(&id) {
            self.history.deleting = Some(id);
            return;
        }
        let current = self.history.id() == Some(&id);
        if current && self.engine.can_stop() {
            self.engine.report("请先完成或停止当前操作", false);
            return;
        }
        self.history.deleting = None;
        self.history.change += 1;
        let Some(store) = &self.history.store else {
            return;
        };
        self.history.deleting_now = Some(id.clone());
        let receiver = store.delete(id.clone());
        cx.spawn_in(win, async move |view, cx| {
            let ok = receiver.recv().await.is_ok();
            let _ = view.update_in(cx, |view, win, cx| {
                if ok {
                    view.forget_tab(&id, win, cx);
                    if view.history.id() == Some(&id) {
                        view.stop();
                        view.dialog.clear();
                        view.conversation.clear();
                        view.weather = None;
                        view.file_text = None;
                        view.prepare_cli();
                        if let Some(source) = &view.config {
                            view.engine.clear_for_model(&source.title());
                        } else {
                            view.engine.clear_local();
                        }
                        view.after_change(win, cx);
                    }
                    view.load_history(view.history.page, win, cx);
                    view.load_workbench(win, cx);
                    view.toast("已删除面板、快捷入口和数据记录", true, win, cx);
                }
                view.history.deleting_now = None;
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn organize(&mut self, cmd: Cmd, win: &Window, cx: &mut Context<Self>) {
        let Some(store) = &self.history.store else {
            return;
        };
        let (receiver, message) = match cmd {
            Cmd::PinPanel(id, pin) => (
                store.pin_workbench(id, pin),
                if pin {
                    "已加入个人工作台"
                } else {
                    "已移除快捷入口，历史仍保留"
                },
            ),
            Cmd::RenamePanel(id, name) => {
                self.tabs.rename(&id, &name);
                if let Some(active) = &mut self.history.current
                    && active.id == id
                {
                    active.title = name.clone();
                }
                (store.rename(id, name), "已修改面板名称")
            }
            Cmd::Regroup(old, name) => {
                let ungroup = name == "未分组";
                self.history.catalog.filter = (!ungroup).then(|| name.clone());
                self.history.catalog.page = 0;
                (
                    store.rename_group(old, name),
                    if ungroup {
                        "已解散分组，面板均保留"
                    } else {
                        "已更新分组名称"
                    },
                )
            }
            Cmd::SetGroup(id, name) => (store.set_group(id, name), "已更新分组"),
            Cmd::MoveShortcut(id, up) => (store.move_shortcut(id, up), "已调整快捷入口顺序"),
            _ => return,
        };
        cx.spawn_in(win, async move |view, cx| {
            if receiver.recv().await.is_ok() {
                let _ = view.update_in(cx, |view, win, cx| {
                    view.load_workbench(win, cx);
                    view.load_history(view.history.page, win, cx);
                    view.toast(message, true, win, cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

impl Drop for View {
    fn drop(&mut self) {
        // WM_CLOSE can arrive without going through any application command.
        self.stop();
        if self.desktop.card_drag.is_some() {
            self.history.dirty();
        }
        self.save_current_panel();
    }
}
