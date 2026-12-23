//! Compile declared local views before handing them to the SQLite worker.
//! A scan keeps bounded details and a running aggregate, never the full log.
use super::{
    Forest, Kind, MAX_ROWS, Model, Node, Records, Stats, Value, display_metric, form_bindings,
    json, numeric, present, projection,
};
use crate::{actions::SAVE_LOCAL_FORM, protocol::valid_calendar_value};
use std::collections::{BTreeMap, HashMap};

pub(super) fn requires_archive(view: &Node) -> bool {
    matches!(view.text("scope"), "all" | "thisMonth")
}

#[derive(Default)]
pub struct Plan(pub(crate) HashMap<String, Vec<Summary>>);

pub(crate) struct Summary {
    view: Node,
    context: Value,
    value: Option<String>,
    period: Option<String>,
    month: Option<(String, String)>,
    total: Stats,
    buckets: BTreeMap<String, Stats>,
    limit: usize,
    category_error: Option<&'static str>,
}

pub(super) struct Computed {
    view: Node,
    context: Value,
    result: Result<Value, String>,
}

impl Plan {
    pub fn new(forest: &Forest) -> Self {
        let month = jiff::ZonedDateTime::now().strftime("%Y-%m").to_string();
        Self::for_month(forest, &month)
    }

    pub(crate) fn for_month(forest: &Forest, month: &str) -> Self {
        let mut plan = Self::default();
        for view in forest.iter().filter(|n| !n.text("sourceId").is_empty()) {
            let Some(source) = forest
                .nodes
                .get(view.text("sourceId"))
                .filter(|n| n.text("actionId") == SAVE_LOCAL_FORM)
            else {
                continue;
            };
            if !forest.attached(&source.id)
                || !forest.attached(&view.id)
                || projection(view, source).is_err()
            {
                continue;
            }
            let entries = plan.0.entry(source.id.clone()).or_default();
            if !requires_archive(view) {
                continue;
            }
            let path = |key: &str| {
                form_bindings(source)
                    .find(|(label, _)| *label == view.text(key))
                    .map(|(_, path)| path.to_owned())
            };
            entries.push(Summary {
                view: view.clone(),
                context: source.props.get("context").cloned().unwrap_or_default(),
                value: path(if view.kind == Kind::Chart {
                    "y"
                } else {
                    "column"
                }),
                period: (view.kind == Kind::Chart).then(|| path("x")).flatten(),
                month: path("dateColumn").map(|key| (key, month.to_owned())),
                total: Stats::default(),
                buckets: BTreeMap::new(),
                limit: view
                    .props
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(MAX_ROWS as u64) as usize,
                category_error: None,
            });
        }
        plan
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

fn date(value: &Value) -> Option<&str> {
    let raw = value.as_str()?;
    let kind = if raw.len() == 10 { "date" } else { "datetime" };
    valid_calendar_value(kind, raw)
        .then(|| raw.get(..10))
        .flatten()
}

impl Summary {
    pub(crate) fn add(&mut self, row: &Model) {
        if self.category_error.is_some() {
            return;
        }
        if let Some((key, month)) = &self.month
            && !date(row.get(key)).is_some_and(|day| day.starts_with(month))
        {
            return;
        }
        let value = self
            .value
            .as_deref()
            .map_or(&Value::Bool(true), |key| row.get(key));
        let Some(period) = &self.period else {
            self.total.add(value);
            return;
        };
        // A bad measurement must not evict an older, valid period.
        if self.view.text("aggregate") == "count" {
            if !present(value) {
                return;
            }
        } else if numeric(value).is_none() {
            return;
        }
        let key = row.get(period);
        if self.view.text("bucket") == "category" {
            if !present(key) || key.is_array() || key.is_object() {
                return;
            }
            let label = key
                .as_str()
                .map_or_else(|| key.to_string(), |s| s.trim().to_owned());
            if label.chars().count() > 80 {
                self.category_error = Some("分类名称超过 80 字，请选择较短的分类列");
                return;
            }
            if self.buckets.len() >= MAX_ROWS && !self.buckets.contains_key(&label) {
                self.category_error = Some("分类超过 120 种，请缩小统计范围或改用其他分类列");
                return;
            }
            self.buckets.entry(label).or_default().add(value);
            return;
        }
        let Some(day) = date(key) else { return };
        let key = if self.view.text("bucket") == "month" {
            &day[..7]
        } else {
            day
        };
        self.buckets.entry(key.to_string()).or_default().add(value);
        if self.buckets.len() > self.limit {
            self.buckets.pop_first();
        }
    }

    pub(crate) fn finish(self, out: &mut Records) {
        let operation = self.view.text("aggregate");
        let result = if self.view.kind == Kind::Metric {
            let mut metric = self.view.clone();
            display_metric(&mut metric, self.total.aggregate(operation));
            Ok(metric.props["value"].clone())
        } else if let Some(message) = self.category_error {
            Err(message.into())
        } else {
            let mut values: Vec<_> = self
                .buckets
                .into_iter()
                .filter_map(|(label, stats)| Some((label, stats.aggregate(operation)?)))
                .collect();
            let categories = self.view.text("bucket") == "category";
            if categories {
                values.sort_by(|(a, x), (b, y)| y.total_cmp(x).then_with(|| a.cmp(b)));
                values.truncate(self.limit);
            }
            if values.iter().any(|(_, n)| !n.is_finite() || n.abs() > 1e12) {
                Err("汇总值超出图表支持的数值范围".into())
            } else if values.is_empty() && categories {
                Err("添加含分类和有效数值的记录后显示统计".into())
            } else if values.is_empty() {
                Err("添加含有效日期和数值的记录后显示趋势".into())
            } else {
                Ok(Value::Array(
                    values
                        .into_iter()
                        .map(|(label, value)| json!({"label":label, "value":value}))
                        .collect(),
                ))
            }
        };
        out.1.insert(
            self.view.id.clone(),
            Computed {
                view: self.view,
                context: self.context,
                result,
            },
        );
    }
}

impl Computed {
    pub(super) fn apply(&self, view: &mut Node, source: &Node) -> Result<(), String> {
        if view.kind != self.view.kind
            || view.props != self.view.props
            || source.props.get("context") != Some(&self.context)
        {
            return Err("正在更新本机统计".into());
        }
        let property = if view.kind == Kind::Metric {
            "value"
        } else {
            "data"
        };
        view.props.insert(property.into(), self.result.clone()?);
        Ok(())
    }
}
