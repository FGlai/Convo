//! A single SQLite writer owns the connection. Reads, bulk saves and shutdown
//! are barriers for pending edits, so a typed value is visible on the next read.
use crate::protocol::{Model, path};
use async_channel::Receiver;
use rusqlite::{Connection, Result, params};
use serde_json::Value;
mod export;
pub use export::export_tool_csv;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(default)]
pub struct CanvasLayout {
    pub hidden: HashSet<String>,
    /// Missing entries are expanded, including panels saved before folding.
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub folded: HashMap<String, CardFold>,
    /// Back to front, in device-independent pixels.
    pub floating: Vec<Position>,
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub enum CardFold {
    Title,
    Summary,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct Position {
    pub id: String,
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone)]
pub struct Panel {
    pub id: String,
    pub title: String,
    pub preview: String,
    pub ndjson: String,
    pub fields: Model,
    pub layout: CanvasLayout,
    pub scene: Option<String>,
    /// A local source label only. Never persist connection settings or keys.
    pub source: String,
}

#[cfg(test)]
mod tests;

#[derive(Debug, Clone)]
pub struct Summary {
    pub id: String,
    pub title: String,
    pub preview: String,
    pub time: String,
    pub group: String,
}

#[derive(Debug)]
pub struct Record {
    pub id: i64,
    pub label: String,
    pub preview: String,
    pub time: String,
}

#[derive(Clone, Debug)]
pub struct RecordContent {
    pub id: i64,
    version: String,
    pub fields: Model,
    pub results: Value,
    pub source: Option<String>,
}

#[derive(Debug, Default)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub more: bool,
}

impl<T> Page<T> {
    fn new(mut items: Vec<T>, limit: usize) -> Self {
        let more = items.len() > limit;
        items.truncate(limit);
        Self { items, more }
    }
}

type Job = Box<dyn FnOnce(&mut Connection) -> Result<()> + Send>;
enum Command {
    Run(Job),
    Edit {
        id: String,
        key: String,
        value: Value,
    },
    Close,
}

pub struct Store {
    commands: mpsc::Sender<Command>,
    temporary: Arc<AtomicBool>,
    pub warnings: Receiver<String>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Drop for Store {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Close);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Store {
    pub fn temporary(&self) -> bool {
        self.temporary.load(Ordering::Relaxed)
    }
    pub fn open() -> std::io::Result<Self> {
        Self::at(database_path())
    }

    /// Queue behind edits. This also lets a user rescue an in-memory session
    /// if the normal data directory is inaccessible.
    pub fn backup(&self, destination: PathBuf) -> Receiver<std::result::Result<(), String>> {
        self.run(move |db| Ok(write_backup(db, &destination)))
    }

    fn at(file: Option<PathBuf>) -> std::io::Result<Self> {
        let (commands, queue) = mpsc::channel();
        let (issues, warnings) = async_channel::unbounded();
        let temporary = Arc::new(AtomicBool::new(false));
        let fallback = temporary.clone();
        let worker = thread::Builder::new()
            .name("convo-sqlite".into())
            .spawn(move || {
                let disk = file.and_then(|file| {
                    fs::create_dir_all(file.parent()?).ok()?;
                    open_disk(&file).ok()
                });
                let mut db = match disk {
                    Some(db) => db,
                    None => {
                        fallback.store(true, Ordering::Relaxed);
                        let _ =
                            issues.try_send("历史库不可用，本次仅临时保存。退出前请备份。".into());
                        let Ok(mut db) = Connection::open_in_memory() else {
                            return;
                        };
                        if initialize(&mut db).is_err() {
                            return;
                        }
                        db
                    }
                };
                let mut pending = HashMap::new();
                let mut since = Instant::now();
                loop {
                    // Coalesce rapid edits per path, including long continuous typing.
                    let command = if pending.is_empty() {
                        let next = queue.recv().unwrap_or(Command::Close);
                        since = Instant::now();
                        Some(next)
                    } else {
                        let wait = Duration::from_millis(160).saturating_sub(since.elapsed());
                        if wait.is_zero() {
                            None
                        } else {
                            queue.recv_timeout(wait).ok()
                        }
                    };
                    if let Some(Command::Edit { id, key, value }) = command {
                        pending.insert((id, key), value);
                        continue;
                    }
                    if !pending.is_empty() && write_edits(&mut db, &pending).is_err() {
                        let _ =
                            issues.try_send("无法保存字段，请检查本地磁盘空间和访问权限".into());
                    }
                    pending.clear();
                    match command {
                        Some(Command::Close) => break,
                        Some(Command::Run(run)) => {
                            if run(&mut db).is_err() {
                                let _ = issues
                                    .try_send("面板或数据记录读写失败，请检查本地历史库".into());
                            }
                        }
                        _ => {}
                    }
                }
            })?;
        Ok(Self {
            commands,
            temporary,
            warnings,
            worker: Some(worker),
        })
    }

    // Requests run even when nobody needs the response, e.g. during shutdown.
    // A failed request closes the reply channel and sends a user-visible warning.
    fn run<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    ) -> Receiver<T> {
        let (tx, rx) = async_channel::bounded(1);
        let _ = self.commands.send(Command::Run(Box::new(move |db| {
            let _ = tx.try_send(job(db)?);
            Ok(())
        })));
        rx
    }

    pub fn save(&self, panel: Panel, record: Option<(String, Value)>) -> Receiver<()> {
        self.run(move |db| {
            let tx = db.transaction()?;
            let timestamp = now();
            let layout = serde_json::to_string(&panel.layout).map_err(|_|rusqlite::Error::InvalidQuery)?;
            tx.execute(
                "INSERT INTO panels(id,title,preview,ndjson,scene,source,layout_json,created_at,updated_at)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?8)
                 ON CONFLICT(id) DO UPDATE SET title=excluded.title, preview=excluded.preview,
                   ndjson=excluded.ndjson, scene=excluded.scene, source=excluded.source,
                   layout_json=excluded.layout_json, updated_at=excluded.updated_at",
                params![
                    panel.id,
                    panel.title,
                    panel.preview,
                    panel.ndjson,
                    panel.scene,
                    panel.source,
                    layout,
                    timestamp
                ],
            )?;
            tx.execute("DELETE FROM panel_data WHERE panel_id=?1", [&panel.id])?;
            {
                let mut insert = tx.prepare_cached(UPSERT_FIELD)?;
                for (key, value) in &panel.fields.0 {
                    insert.execute(params![panel.id, key, value.to_string(), timestamp])?;
                }
            }
            if let Some((label, results)) = record {
                insert_record(&tx, &panel.id, &label, &panel.fields, results, None)?;
            }
            tx.commit()
        })
    }

    pub fn save_layout(&self, id: String, layout: CanvasLayout) -> Receiver<()> {
        self.run(move |db| {
            let data = serde_json::to_string(&layout).map_err(|_| rusqlite::Error::InvalidQuery)?;
            db.execute(
                "UPDATE panels SET layout_json=?1 WHERE id=?2",
                params![data, id],
            )?;
            Ok(())
        })
    }

    pub fn edit(&self, id: &str, key: &str, value: Value) {
        let _ = self.commands.send(Command::Edit {
            id: id.into(),
            key: key.into(),
            value,
        });
    }

    pub fn list(&self, offset: usize, limit: usize) -> Receiver<Page<Summary>> {
        self.list_group(offset, limit, None)
    }

    pub fn list_group(
        &self,
        offset: usize,
        limit: usize,
        group: Option<String>,
    ) -> Receiver<Page<Summary>> {
        self.browse(offset, limit, group, String::new())
    }

    pub fn browse(
        &self,
        offset: usize,
        limit: usize,
        group: Option<String>,
        text: String,
    ) -> Receiver<Page<Summary>> {
        self.run(move |db| {
            // Keep both browse paths index backed and use literal substring
            // matching, including punctuation such as '%' and '_' in titles.
            let mut query=String::from(
                "SELECT id,title,preview,strftime('%m/%d %H:%M',updated_at/1000,'unixepoch','localtime'),group_name
                 FROM panels WHERE 1=1");
            let mut parameters:Vec<&dyn rusqlite::ToSql>=Vec::new();
            if let Some(group)=&group {
                query.push_str(" AND group_name=?");
                parameters.push(group);
            }
            let text=text.trim();
            if !text.is_empty() {
                query.push_str(" AND (instr(lower(title),lower(?))>0 OR instr(lower(preview),lower(?))>0 OR instr(lower(group_name),lower(?))>0)");
                parameters.extend([&text as &dyn rusqlite::ToSql;3]);
            }
            let count=limit.saturating_add(1);
            parameters.push(&count);
            parameters.push(&offset);
            query.push_str(" ORDER BY updated_at DESC,rowid DESC LIMIT ? OFFSET ?");
            let mut statement=db.prepare_cached(&query)?;
            let items=statement.query_map(parameters.as_slice(),summary)?.collect::<Result<_>>()?;
            Ok(Page::new(items,limit))
        })
    }

    pub fn rename(&self, id: String, title: String) -> Receiver<()> {
        self.run(move |db| {
            let name = title.trim();
            if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
                return Err(rusqlite::Error::InvalidQuery);
            }
            db.execute("UPDATE panels SET title=?2 WHERE id=?1", params![id, name])?;
            Ok(())
        })
    }

    pub fn rename_group(&self, old: String, new: String) -> Receiver<()> {
        self.run(move |db| {
            let name = new.trim();
            if old == "未分组"
                || name.is_empty()
                || name.chars().count() > 40
                || name.chars().any(char::is_control)
            {
                return Err(rusqlite::Error::InvalidQuery);
            }
            db.execute(
                "UPDATE panels SET group_name=?2 WHERE group_name=?1",
                params![old, name],
            )?;
            Ok(())
        })
    }

    pub fn groups(&self) -> Receiver<Vec<(String, usize)>> {
        self.run(|db| {
            let mut query = db.prepare_cached(
                "SELECT group_name,COUNT(*) FROM panels GROUP BY group_name ORDER BY group_name COLLATE NOCASE"
            )?;
            query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect()
        })
    }

    pub fn set_group(&self, id: String, group: String) -> Receiver<()> {
        self.run(move |db| {
            let name = group.trim();
            if name.is_empty() || name.chars().count() > 40 || name.chars().any(char::is_control) {
                return Err(rusqlite::Error::InvalidQuery);
            }
            db.execute(
                "UPDATE panels SET group_name=?2 WHERE id=?1",
                params![id, name],
            )?;
            Ok(())
        })
    }

    pub fn pin_workbench(&self, panel_id: String, pinned: bool) -> Receiver<()> {
        self.run(move |db| {
            if pinned {
                db.execute(
                    "INSERT INTO workbench(panel_id,position)
                     VALUES(?1,COALESCE((SELECT MAX(position)+1 FROM workbench),0))
                     ON CONFLICT(panel_id) DO NOTHING",
                    [panel_id],
                )?;
            } else {
                db.execute("DELETE FROM workbench WHERE panel_id=?1", [panel_id])?;
            }
            Ok(())
        })
    }

    pub fn move_shortcut(&self, id: String, up: bool) -> Receiver<()> {
        self.run(move |db| {
            use rusqlite::OptionalExtension;
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let adjacent = if up {
                "SELECT MAX(position) FROM workbench WHERE position < ?1"
            } else {
                "SELECT MIN(position) FROM workbench WHERE position > ?1"
            };
            if let Some(position) = tx.query_row("SELECT position FROM workbench WHERE panel_id=?1",
                [id], |row|row.get::<_,i64>(0)).optional()?
                && let Some(other) = tx.query_row(adjacent, [position], |row|row.get::<_,Option<i64>>(0))? {
                tx.execute("UPDATE workbench SET position=CASE position WHEN ?1 THEN ?2 ELSE ?1 END WHERE position IN (?1,?2)", params![position, other])?;
            }
            tx.commit()
        })
    }

    pub fn workbench(&self) -> Receiver<Vec<Summary>> {
        self.run(|db| {
            let mut statement = db.prepare_cached(
                "SELECT p.id,p.title,p.preview,
                        strftime('%m/%d %H:%M',p.updated_at/1000,'unixepoch','localtime'),p.group_name
                 FROM workbench w JOIN panels p ON p.id=w.panel_id ORDER BY w.position,w.rowid",
            )?;
            statement.query_map([],summary)?.collect()
        })
    }

    pub fn preference(&self, key: &'static str) -> Receiver<Option<String>> {
        self.run(move |db| {
            use rusqlite::OptionalExtension;
            db.query_row("SELECT value FROM preferences WHERE key=?1", [key], |row| {
                row.get(0)
            })
            .optional()
        })
    }

    pub fn set_preference(&self, key: &'static str, value: String) -> Receiver<()> {
        self.run(move |db| {
            db.execute(
                "INSERT INTO preferences(key,value) VALUES(?1,?2)
                        ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                params![key, value],
            )?;
            Ok(())
        })
    }

    /// A launcher owns one persistent page per plugin id, independently of
    /// inserted copies. Never silently migrate a saved page to a newer schema.
    pub fn open_tool(&self, plugin: &crate::templates::Plugin) -> Receiver<String> {
        let plugin = plugin.clone();
        self.run(move |db| {
            use crate::stream::{Origin, Stream};
            use rusqlite::OptionalExtension;
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let found = tx.query_row(
                "SELECT id FROM panels WHERE tool_id IN (?1, ?2) ORDER BY tool_id=?1 DESC LIMIT 1",
                params![plugin.id, crate::profile::previous_tool(&plugin.id)],
                |row| row.get::<_, String>(0),
            ).optional()?;
            if let Some(id) = found {
                tx.commit()?;
                return Ok(id);
            }
            let id = uuid::Uuid::new_v4().to_string();
            let mut stream = Stream::default();
            stream
                .insert_template(&plugin, "tool", Origin::Editor)
                .map_err(|_| rusqlite::Error::InvalidQuery)?;
            tx.execute(
                "INSERT INTO panels(id,title,preview,ndjson,created_at,updated_at,source,tool_id)
                 VALUES(?1,?2,?3,?4,?5,?5,'local',?6)",
                params![
                    id,
                    plugin.name,
                    plugin.description,
                    stream.forest.snapshot(),
                    now(),
                    plugin.id
                ],
            )?;
            // On first open, materialize defaults from the snapshot. In
            // particular, calendar defaults should follow the local clock.
            tx.commit()?;
            Ok(id)
        })
    }

    pub fn load(&self, id: String) -> Receiver<Panel> {
        self.run(move |db| {
            let tx = db.transaction()?;
            let mut panel = tx.query_row(
                "SELECT id,title,preview,ndjson,scene,source,layout_json FROM panels WHERE id=?1",
                [&id],
                |row| {
                    Ok(Panel {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        preview: row.get(2)?,
                        ndjson: row.get(3)?,
                        scene: row.get(4)?,
                        source: row.get(5)?,
                        layout: serde_json::from_str(&row.get::<_, String>(6)?).unwrap_or_default(),
                        fields: Model::default(),
                    })
                },
            )?;
            {
                let mut statement = tx.prepare_cached(
                    "SELECT key,value_json FROM panel_data WHERE panel_id=?1 ORDER BY rowid",
                )?;
                let mut rows = statement.query([&id])?;
                while let Some(row) = rows.next()? {
                    let key: String = row.get(0)?;
                    let value: String = row.get(1)?;
                    if path(&key).is_none() || panel.fields.0.len() >= crate::stream::MAX_NODES {
                        return Err(rusqlite::Error::InvalidQuery);
                    }
                    panel.fields.set(&key, from_json(&value)?);
                }
            }
            tx.commit()?;
            Ok(panel)
        })
    }

    pub fn save_record(&self, id: String, label: String, fields: Model) -> Receiver<bool> {
        self.run(move |db| insert_record(db, &id, &label, &fields, Value::Null, None).map(|_| true))
    }

    pub fn save_form(
        &self,
        panel: String,
        button: String,
        label: String,
        fields: Model,
    ) -> Receiver<bool> {
        self.commit_form(panel, button, label, fields, None, Vec::new())
    }

    /// Insert or correct the record and clear the submitted draft in one
    /// transaction. A later keystroke, including one in another window, wins.
    /// Removing the stored override lets the next session resolve autoFill.
    pub fn commit_form(
        &self,
        panel: String,
        button: String,
        label: String,
        fields: Model,
        expected: Option<RecordContent>,
        clear: Vec<String>,
    ) -> Receiver<bool> {
        self.run(move |db| {
            let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            if let Some(expected)=expected {
                // The token also protects a newly inserted entry if SQLite
                // reuses the id of a removed row with identical values.
                if expected.fields.0.keys().any(|key| !fields.0.contains_key(key)) {
                    return Ok(false);
                }
                let changed = tx.execute(
                    "UPDATE panel_records SET fields_json=?1, preview=?2, version=lower(hex(randomblob(16)))
                     WHERE panel_id=?3 AND id=?4 AND source_id=?5 AND version=?6",
                    params![fields_json(&fields)?, preview(&fields), panel, expected.id,
                        button, expected.version],
                )?;
                if changed!=1 {return Ok(false);}
            }else{
                insert_record(&tx,&panel,&label,&fields,Value::Null,Some(&button))?;
            }
            if !clear.is_empty(){
                let mut reset=tx.prepare_cached(
                    "DELETE FROM panel_data WHERE panel_id=?1 AND key=?2 AND value_json=?3"
                )?;
                for key in clear {
                    if let Some(value)=fields.0.get(&key) {
                        reset.execute(params![panel,key,value.to_string()])?;
                    }
                }
            }
            tx.commit()?;
            Ok(true)
        })
    }
    pub fn delete_record(&self, panel: String, expected: RecordContent) -> Receiver<bool> {
        self.run(move |db| {
            Ok(db.execute(
                "DELETE FROM panel_records WHERE panel_id=?1 AND id=?2 AND version=?3",
                params![panel, expected.id, expected.version],
            )? == 1)
        })
    }

    /// Scan each form once, only going beyond the bounded detail window for
    /// declared full-history views. SQLite orders the scan newest first.
    pub fn form_rows(
        &self,
        panel: String,
        plan: crate::analysis::Plan,
    ) -> Receiver<crate::analysis::Records> {
        self.run(move |db| {
            let mut records = crate::analysis::Records::default();
            let mut statement = db.prepare_cached(
                "SELECT fields_json FROM panel_records WHERE panel_id=?1 AND source_id=?2 ORDER BY id DESC LIMIT ?3"
            )?;
            for (source, mut views) in plan.0 {
                let limit = if views.is_empty() { crate::analysis::MAX_ROWS as i64 } else { -1 };
                let fields = statement.query_map(params![panel,source,limit], |row| {
                    let text: String = row.get(0)?;
                    Ok(Model(from_json(&text)?))
                })?;
                let mut rows = Vec::new();
                for field in fields {
                    let field = field?;
                    for view in &mut views {
                        view.add(&field);
                    }
                    if rows.len() < crate::analysis::MAX_ROWS {
                        rows.push(field);
                    }
                }
                for view in views {
                    view.finish(&mut records);
                }
                rows.reverse();
                records.0.insert(source, rows);
            }
            Ok(records)
        })
    }

    pub fn records(&self, id: String, offset: usize, limit: usize) -> Receiver<Page<Record>> {
        self.search_records(id, String::new(), offset, limit)
    }

    pub fn search_records(
        &self,
        id: String,
        query: String,
        offset: usize,
        limit: usize,
    ) -> Receiver<Page<Record>> {
        self.run(move |db| {
            let mut statement = db.prepare_cached(
                "SELECT id,label,preview,strftime('%m/%d %H:%M:%S',created_at/1000,'unixepoch','localtime')
                 FROM panel_records WHERE panel_id=?1 AND
                 (?4='' OR instr(lower(label),lower(?4))>0 OR EXISTS
                  (SELECT 1 FROM json_each(panel_records.fields_json) AS field
                   WHERE instr(lower(field.value),lower(?4))>0))
                 ORDER BY id DESC LIMIT ?2 OFFSET ?3"
            )?;
            let items = statement.query_map(params![id, limit + 1, offset,query], |row| {
                Ok(Record { id: row.get(0)?, label: row.get(1)?, preview: row.get(2)?, time: row.get(3)? })
            })?.collect::<Result<_>>()?;
            Ok(Page::new(items, limit))
        })
    }

    pub fn record(&self, panel_id: String, record: i64) -> Receiver<RecordContent> {
        self.run(move |db| {
            let (fields, results, source,version): (String, String, Option<String>,String) = db.query_row(
                "SELECT fields_json,result_json,source_id,version FROM panel_records WHERE panel_id=?1 AND id=?2",
                params![panel_id, record],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?,row.get(3)?)),
            )?;
            Ok(RecordContent {
                id:record,
                version,
                fields: Model(from_json(&fields)?),
                results: from_json(&results)?,
                source,
            })
        })
    }

    pub fn delete(&self, id: String) -> Receiver<()> {
        self.run(move |db| {
            db.execute("DELETE FROM panels WHERE id=?1", [&id])?;
            Ok(())
        })
    }
}

/// CLI backup never initializes, upgrades or creates its source.
pub fn backup(destination: &Path) -> std::result::Result<(), String> {
    let source = database_path().ok_or("找不到 Convo 数据目录")?;
    backup_file(&source, destination)
}

fn backup_file(source: &Path, destination: &Path) -> std::result::Result<(), String> {
    let db = Connection::open_with_flags(source, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| "无法读取本地历史库，请确认数据目录")?;
    write_backup(&db, destination)
}

fn write_backup(db: &Connection, destination: &Path) -> std::result::Result<(), String> {
    let path = std::path::absolute(destination).map_err(|_| "备份路径无效")?;
    if path.exists() {
        return Err("目标已存在，请使用新的备份文件名".into());
    }
    let parent = path.parent().ok_or("请选择有效的备份目录")?;
    let tmp = tempfile::Builder::new()
        .prefix(".convo-")
        .tempfile_in(parent)
        .map_err(|_| "无法在目标目录创建备份")?
        .into_temp_path();
    db.execute("VACUUM INTO ?1", [tmp.to_str().ok_or("备份路径无效")?])
        .map_err(|_| "无法备份本地历史库，请检查剩余空间和数据库状态")?;
    {
        let copy = Connection::open_with_flags(&tmp, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| "无法读取备份")?;
        let verified = copy.query_row(
            "SELECT (SELECT quick_check FROM pragma_quick_check LIMIT 1)='ok'
             AND NOT EXISTS(SELECT 1 FROM pragma_foreign_key_check)
             AND (SELECT count(*) FROM sqlite_schema WHERE type='table'
                 AND name IN ('panels','panel_records','panel_data'))=3",
            [],
            |r| r.get::<_, bool>(0),
        );
        if !matches!(verified, Ok(true)) {
            return Err("备份完整性检查失败".into());
        }
    }
    tmp.persist_noclobber(path)
        .map_err(|_| "目标已存在或不可写，未覆盖文件".to_owned())
}

fn database_path() -> Option<PathBuf> {
    crate::profile::database()
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis() as i64)
}

fn summary(row: &rusqlite::Row<'_>) -> Result<Summary> {
    Ok(Summary {
        id: row.get(0)?,
        title: row.get(1)?,
        preview: row.get(2)?,
        time: row.get(3)?,
        group: row.get(4)?,
    })
}

fn open_disk(path: &Path) -> Result<Connection> {
    // PRAGMA journal_mode can return BUSY without invoking SQLite's busy
    // handler when two processes initialize a new WAL database together.
    let start = Instant::now();
    let mut delay = Duration::from_millis(12);
    loop {
        let result = Connection::open(path).and_then(|mut db| {
            initialize(&mut db)?;
            Ok(db)
        });
        if let Err(error) = &result
            && matches!(
                error.sqlite_error_code(),
                Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
            )
            && start.elapsed() < Duration::from_secs(4)
        {
            thread::sleep(delay);
            delay = (delay * 2).min(Duration::from_millis(250));
            continue;
        }
        return result;
    }
}

fn initialize(db: &mut Connection) -> Result<()> {
    db.busy_timeout(Duration::from_secs(2))?;
    db.execute_batch(
        "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON;",
    )?;
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS panels (
             id TEXT PRIMARY KEY,
             title TEXT NOT NULL,
             preview TEXT NOT NULL DEFAULT '',
             ndjson TEXT NOT NULL,
             created_at INTEGER NOT NULL,
             updated_at INTEGER NOT NULL,
             scene TEXT,
             source TEXT NOT NULL DEFAULT 'local',
             tool_id TEXT,
             group_name TEXT NOT NULL DEFAULT '未分组',
             layout_json TEXT NOT NULL DEFAULT '{}'
         );
         CREATE INDEX IF NOT EXISTS panels_updated_at ON panels(updated_at);
         CREATE TABLE IF NOT EXISTS panel_data (
             panel_id TEXT NOT NULL REFERENCES panels(id) ON DELETE CASCADE,
             key TEXT NOT NULL,
             value_json TEXT NOT NULL,
             updated_at INTEGER NOT NULL,
             PRIMARY KEY(panel_id,key)
         );
         CREATE TABLE IF NOT EXISTS panel_records (
             id INTEGER PRIMARY KEY,
             panel_id TEXT NOT NULL REFERENCES panels(id) ON DELETE CASCADE,
             label TEXT NOT NULL,
             preview TEXT NOT NULL,
             fields_json TEXT NOT NULL,
             result_json TEXT NOT NULL DEFAULT 'null',
             source_id TEXT,
             version TEXT NOT NULL DEFAULT '',
             created_at INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS records_by_panel ON panel_records(panel_id,id);",
    )?;
    for (name, default) in [("group_name", "未分组"), ("layout_json", "{}")] {
        if !tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('panels') WHERE name=?1)",
            [name],
            |row| row.get::<_, bool>(0),
        )? {
            tx.execute_batch(&format!(
                "ALTER TABLE panels ADD COLUMN {name} TEXT NOT NULL DEFAULT '{default}'"
            ))?;
        }
    }
    if !tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('panels') WHERE name='tool_id')",
        [],
        |row| row.get::<_, bool>(0),
    )? {
        tx.execute_batch("ALTER TABLE panels ADD COLUMN tool_id TEXT")?;
    }
    tx.execute_batch(
        "CREATE UNIQUE INDEX IF NOT EXISTS panels_tool ON panels(tool_id) WHERE tool_id IS NOT NULL;
         CREATE INDEX IF NOT EXISTS panels_group ON panels(group_name,updated_at);
         CREATE TABLE IF NOT EXISTS workbench (
             panel_id TEXT PRIMARY KEY REFERENCES panels(id) ON DELETE CASCADE,
             position INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS workbench_position ON workbench(position);
         CREATE TABLE IF NOT EXISTS preferences(key TEXT PRIMARY KEY, value TEXT NOT NULL);",
    )?;
    if !tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('panel_records') WHERE name='result_json')",
        [],
        |row| row.get::<_, bool>(0),
    )? {
        tx.execute_batch(
            "ALTER TABLE panel_records ADD COLUMN result_json TEXT NOT NULL DEFAULT 'null'",
        )?;
    }
    if !tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('panel_records') WHERE name='source_id')",
        [],
        |row| row.get::<_, bool>(0),
    )? {
        tx.execute_batch("ALTER TABLE panel_records ADD COLUMN source_id TEXT")?;
    }
    if !tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('panel_records') WHERE name='version')",
        [],
        |row| row.get::<_, bool>(0),
    )? {
        tx.execute_batch(
            "ALTER TABLE panel_records ADD COLUMN version TEXT NOT NULL DEFAULT '';
             UPDATE panel_records SET version=lower(hex(randomblob(16)))",
        )?;
    }
    tx.execute_batch(
        "CREATE INDEX IF NOT EXISTS records_by_source ON panel_records(panel_id,source_id,id)",
    )?;
    // Upgrade early builds which used Unix seconds and had no source metadata.
    let legacy: bool = tx.query_row(
        "SELECT NOT EXISTS(SELECT 1 FROM pragma_table_info('panels') WHERE name='source')",
        [],
        |row| row.get(0),
    )?;
    if legacy {
        tx.execute_batch(
            "ALTER TABLE panels ADD COLUMN scene TEXT;
             ALTER TABLE panels ADD COLUMN source TEXT NOT NULL DEFAULT 'local';
             UPDATE panels SET created_at=created_at*1000, updated_at=updated_at*1000;
             UPDATE panel_data SET updated_at=updated_at*1000;",
        )?;
    }
    tx.commit()
}

fn from_json<T: serde::de::DeserializeOwned>(raw: &str) -> Result<T> {
    serde_json::from_str(raw).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })
}

const UPSERT_FIELD: &str =
    "INSERT INTO panel_data(panel_id,key,value_json,updated_at) VALUES(?1,?2,?3,?4)
     ON CONFLICT(panel_id,key) DO UPDATE SET value_json=excluded.value_json,updated_at=excluded.updated_at";

fn write_edits(db: &mut Connection, edits: &HashMap<(String, String), Value>) -> Result<()> {
    let timestamp = now();
    let tx = db.transaction()?;
    {
        let mut insert = tx.prepare_cached(UPSERT_FIELD)?;
        for ((id, key), value) in edits {
            insert.execute(params![id, key, value.to_string(), timestamp])?;
        }
    }
    tx.commit()
}

fn preview(fields: &Model) -> String {
    let preview = fields
        .0
        .values()
        .filter_map(|v| match v {
            Value::String(text) if !text.trim().is_empty() => {
                Some(text.trim().chars().take(36).collect())
            }
            Value::Number(n) => Some(n.to_string()),
            Value::Array(items) => Some(format!("{} 项", items.len())),
            _ => None,
        })
        .take(3)
        .collect::<Vec<String>>()
        .join(" · ")
        .replace(['\r', '\n'], " ");
    if preview.is_empty() {
        format!("{} 个字段", fields.0.len())
    } else {
        preview
    }
}

fn fields_json(fields: &Model) -> Result<String> {
    serde_json::to_string(&fields.0).map_err(|_| rusqlite::Error::InvalidQuery)
}

fn insert_record(
    db: &Connection,
    id: &str,
    label: &str,
    fields: &Model,
    results: Value,
    source_id: Option<&str>,
) -> Result<()> {
    db.execute(
        "INSERT INTO panel_records(panel_id,label,preview,fields_json,result_json,created_at,source_id,version)
         VALUES(?1,?2,?3,?4,?5,?6,?7,lower(hex(randomblob(16))))",
        params![
            id,
            label,
            preview(fields),
            fields_json(fields)?,
            results.to_string(),
            now(),
            source_id
        ],
    )?;
    Ok(())
}
