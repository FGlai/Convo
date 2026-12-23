//! Local projections. Only a copy used for rendering receives computed data.
//! Neither wire snapshots nor the model conversation contain these rows.
use crate::{
    actions::{SAVE_LOCAL_FORM, form_bindings},
    protocol::{Kind, Model, Node, pretty_value},
    stream::Forest,
};
use serde_json::{Value, json};
use std::collections::HashMap;

mod history;
pub use history::Plan;

pub const MAX_ROWS: usize = 120;
pub const AGGREGATES: [&str; 5] = ["sum", "average", "min", "max", "count"];

#[derive(Default)]
pub struct Records(
    pub HashMap<String, Vec<Model>>,
    HashMap<String, history::Computed>,
);

fn numeric(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.trim().parse().ok())
        .filter(|x| x.is_finite())
}

fn present(value: &Value) -> bool {
    !value.is_null() && value.as_str().is_none_or(|s| !s.trim().is_empty())
}

#[derive(Default)]
struct Stats {
    present: u64,
    numbers: u64,
    sum: f64,
    min: f64,
    max: f64,
}

impl Stats {
    fn add(&mut self, value: &Value) {
        if present(value) {
            self.present += 1;
        }
        if let Some(n) = numeric(value) {
            self.min = if self.numbers == 0 {
                n
            } else {
                self.min.min(n)
            };
            self.max = if self.numbers == 0 {
                n
            } else {
                self.max.max(n)
            };
            self.sum += n;
            self.numbers += 1;
        }
    }

    fn aggregate(&self, operation: &str) -> Option<f64> {
        match operation {
            "count" => Some(self.present as f64),
            _ if self.numbers == 0 => None,
            "sum" => Some(self.sum),
            "average" => Some(self.sum / self.numbers as f64),
            "min" => Some(self.min),
            "max" => Some(self.max),
            _ => None,
        }
    }
}

fn metric<'a>(node: &mut Node, values: impl Iterator<Item = &'a Value>) {
    let mut stats = Stats::default();
    for value in values {
        stats.add(value);
    }
    display_metric(node, stats.aggregate(node.text("aggregate")));
}

fn display_metric(node: &mut Node, value: Option<f64>) {
    let text = value.filter(|v| v.is_finite()).map_or_else(
        || "—".into(),
        |value| {
            let precision = node
                .props
                .get("precision")
                .and_then(Value::as_u64)
                .unwrap_or(2)
                .min(8) as usize;
            let formatted = format!("{value:.precision$}");
            let number = if precision > 0 && !node.props.contains_key("precision") {
                formatted.trim_end_matches('0').trim_end_matches('.')
            } else {
                &formatted
            };
            format!("{number}{}", node.text("unit"))
        },
    );
    node.props.insert("value".into(), text.into());
}

/// Use the same column resolution for plugin preflight and live streams.
/// A saved-row projection cannot itself be used as another projection's input.
pub(crate) fn projection(node: &Node, source: &Node) -> Result<Vec<usize>, String> {
    let columns: Vec<_> =
        if source.kind == Kind::Button && source.text("actionId") == SAVE_LOCAL_FORM {
            form_bindings(source).map(|(name, _)| name).collect()
        } else if source.kind == Kind::Table && source.text("sourceId").is_empty() {
            source
                .array("columns")
                .iter()
                .filter_map(Value::as_str)
                .collect()
        } else {
            return Err("请使用原始表格或本机保存按钮作为数据源".into());
        };
    let index = |name: &str| {
        let mut matches = columns.iter().enumerate().filter(|(_, col)| **col == name);
        let (i, _) = matches
            .next()
            .ok_or_else(|| format!("数据源中找不到「{name}」列"))?;
        if matches.next().is_some() {
            return Err(format!("数据源中有多个「{name}」列"));
        }
        Ok(i)
    };
    if history::requires_archive(node) {
        if source.kind != Kind::Button {
            return Err("跨期统计需要引用本机保存按钮".into());
        }
        if node.text("scope") == "thisMonth" {
            index(node.text("dateColumn"))?;
        }
    }
    match node.kind {
        Kind::Table => node
            .array("columns")
            .iter()
            .filter_map(Value::as_str)
            .map(index)
            .collect(),
        Kind::Metric if node.text("aggregate") == "count" && node.text("column").is_empty() => {
            Ok(vec![])
        }
        Kind::Metric => Ok(vec![index(node.text("column"))?]),
        Kind::Chart => Ok(vec![index(node.text("x"))?, index(node.text("y"))?]),
        _ => Err("组件不支持此数据源".into()),
    }
}

impl Records {
    /// Sources are direct references to one static table or a confirmed
    /// local-save action. No query language, recursive links or code execution.
    pub fn populate(&self, node: &mut Node, forest: &Forest, model: &Model) -> Result<(), String> {
        if node.text("sourceId").is_empty() {
            if node.kind == Kind::Metric && AGGREGATES.contains(&node.text("aggregate")) {
                let values = model.resolve(node);
                metric(node, values.values());
            }
            return Ok(());
        }
        let Some(source) = forest.nodes.get(node.text("sourceId")) else {
            return Err("等待数据源".into());
        };
        if !forest.attached(&source.id) {
            return Err("等待数据源挂载".into());
        }
        let selected = projection(node, source)?;
        if history::requires_archive(node) {
            return self
                .1
                .get(&node.id)
                .ok_or("正在汇总本机历史")?
                .apply(node, source);
        }
        let rows: Vec<Vec<&Value>> = if source.kind == Kind::Button {
            let bindings: Vec<_> = form_bindings(source).collect();
            let records = self.0.get(&source.id).ok_or("正在读取本机记录")?;
            records
                .iter()
                .map(|row| bindings.iter().map(|(_, key)| row.get(key)).collect())
                .collect()
        } else {
            source
                .array("rows")
                .iter()
                .filter_map(Value::as_array)
                .map(|row| row.iter().collect())
                .collect()
        };
        let limit = node
            .props
            .get("limit")
            .and_then(Value::as_u64)
            .map(|count| (count as usize).min(MAX_ROWS))
            .unwrap_or_else(|| {
                if node.kind == Kind::Metric {
                    rows.len()
                } else {
                    MAX_ROWS
                }
            });
        let rows = &rows[rows.len().saturating_sub(limit)..];
        match node.kind {
            Kind::Table => {
                let displayed = rows
                    .iter()
                    .map(|row| Value::Array(selected.iter().map(|&i| row[i].clone()).collect()))
                    .collect();
                node.props.insert("rows".into(), Value::Array(displayed));
            }
            Kind::Metric => {
                if selected.is_empty() {
                    display_metric(node, Some(rows.len() as f64));
                } else {
                    let column = selected[0];
                    metric(node, rows.iter().map(|row| row[column]));
                }
            }
            Kind::Chart => {
                let (x, y) = (selected[0], selected[1]);
                let points = rows
                    .iter()
                    .filter_map(|row| {
                        let number = numeric(row[y]).filter(|v| v.abs() <= 1e12)?;
                        Some(json!({"label":pretty_value(row[x]), "value":number}))
                    })
                    .collect::<Vec<_>>();
                if points.is_empty() {
                    return Err("添加数值记录后显示趋势".into());
                }
                node.props.insert("data".into(), Value::Array(points));
            }
            _ => return Err("组件不支持此数据源".into()),
        }
        Ok(())
    }
}
