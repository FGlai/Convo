//! Deliberate local exports. Never read drafts, external replies or another
//! button's rows. The column order comes from the saved form definition.
use super::{Connection, Model, Path, PathBuf, Receiver, Store, Value, database_path, params};
use crate::{
    actions::{SAVE_LOCAL_FORM, form_bindings},
    protocol::Node,
    stream::Stream,
};
use std::io::{self, BufWriter, Write};

enum Selection<'a> {
    Panel(&'a str),
    Tool(&'a str),
}

impl Store {
    pub fn export_csv(
        &self,
        panel: String,
        source: String,
        file: PathBuf,
    ) -> Receiver<Result<u64, String>> {
        self.run(move |db| {
            Ok(write_csv(
                db,
                Selection::Panel(&panel),
                Some(&source),
                &file,
            ))
        })
    }
}

pub fn export_tool_csv(tool: &str, source: Option<&str>, file: &Path) -> Result<u64, String> {
    let path = database_path().ok_or("找不到 Convo 数据目录")?;
    let mut db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| "无法读取本地历史库，请确认数据目录")?;
    write_csv(&mut db, Selection::Tool(tool), source, file)
}

fn write_csv(
    db: &mut Connection,
    selection: Selection<'_>,
    source: Option<&str>,
    file: &Path,
) -> Result<u64, String> {
    let path = std::path::absolute(file).map_err(|_| "无效的 CSV 路径")?;
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("csv"))
    {
        return Err("导出文件需要 .csv 后缀".into());
    }
    if path.exists() {
        return Err("目标已存在，请使用新的 CSV 文件名".into());
    }
    let tx = db.transaction().map_err(|_| "无法打开本机历史库")?;
    let read = |row: &rusqlite::Row<'_>| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?));
    let (panel, saved) = match selection {
        Selection::Panel(id) => tx.query_row("SELECT id,ndjson FROM panels WHERE id=?1", [id], read),
        Selection::Tool(id) => tx.query_row(
            "SELECT id,ndjson FROM panels WHERE tool_id IN (?1, ?2) ORDER BY tool_id=?1 DESC LIMIT 1",
            params![id, crate::profile::previous_tool(id)], read),
    }
        .map_err(|_| "没有找到已保存的工具页面")?;
    let stream = Stream::from_snapshot(&saved, Model::default())?;
    let mut sources = stream
        .forest
        .iter()
        .filter(|n| n.text("actionId") == SAVE_LOCAL_FORM && source.is_none_or(|id| id == n.id));
    let button = sources.next().ok_or("未找到这个本机保存按钮")?;
    if sources.next().is_some() {
        return Err("页面含多个表单，请通过 --source 指定保存按钮 ID".into());
    }
    stream.forest.check_action(button)?;
    let mut tmp = tempfile::Builder::new()
        .prefix(".convo-")
        .tempfile_in(path.parent().ok_or("无效的目录")?)
        .map_err(|_| "无法在所选文件夹创建 CSV")?;
    let count =
        write_rows(&tx, &panel, button, &mut tmp).map_err(|_| "导出失败，请检查记录和剩余空间")?;
    if count == 0 {
        return Err("该表单还没有已保存的记录".into());
    }
    tx.commit().map_err(|_| "读取本地记录失败")?;
    tmp.as_file().sync_all().map_err(|_| "无法写入 CSV 文件")?;
    tmp.persist_noclobber(path)
        .map_err(|_| "目标已存在或不可写，未覆盖文件")?;
    Ok(count)
}

fn write_rows(
    db: &Connection,
    panel: &str,
    button: &Node,
    file: impl Write,
) -> Result<u64, Box<dyn std::error::Error>> {
    let mut out = BufWriter::new(file);
    out.write_all(b"\xef\xbb\xbf")?;
    let columns: Vec<_> = form_bindings(button).collect();
    for (index, (label, _)) in columns.iter().enumerate() {
        cell(&mut out, index, label, true)?;
    }
    out.write_all(b"\r\n")?;
    let mut statement = db.prepare(
        "SELECT fields_json FROM panel_records WHERE panel_id=?1 AND source_id=?2 ORDER BY id",
    )?;
    let mut rows = statement.query(params![panel, button.id])?;
    let mut count = 0;
    while let Some(row) = rows.next()? {
        let values: serde_json::Map<String, Value> =
            serde_json::from_str(&row.get::<_, String>(0)?)?;
        for (index, (_, key)) in columns.iter().enumerate() {
            match values.get(*key) {
                None | Some(Value::Null) => cell(&mut out, index, "", false)?,
                Some(Value::String(s)) => cell(&mut out, index, s, true)?,
                Some(v) => cell(&mut out, index, &v.to_string(), false)?,
            }
        }
        out.write_all(b"\r\n")?;
        count += 1;
    }
    out.flush()?;
    Ok(count)
}

fn cell(out: &mut impl Write, index: usize, value: &str, text: bool) -> io::Result<()> {
    if index > 0 {
        out.write_all(b",")?;
    }
    out.write_all(b"\"")?;
    // Quoting alone doesn't stop spreadsheet programs from evaluating formulas.
    // Apply the same protection to plugin-supplied labels and user-entered text.
    let first =
        value.trim_start_matches(|c: char| c.is_whitespace() || c.is_control() || c == '\u{feff}');
    if text
        && (value.starts_with(['\t', '\r', '\n'])
            || first.starts_with(['=', '+', '-', '@', '＝', '＋', '－', '＠']))
    {
        out.write_all(b"'")?;
    }
    out.write_all(value.replace('"', "\"\"").as_bytes())?;
    out.write_all(b"\"")
}
