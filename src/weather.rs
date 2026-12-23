use crate::{
    actions::Request,
    model::{self, Connection, Output},
};
use regex::Regex;
use reqwest::{Client, redirect::Policy};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::LazyLock, time::Duration};
use time::{Date, Month, OffsetDateTime};

type Sender = async_channel::Sender<Output>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub city: String,
    pub period: String,
}

impl Query {
    pub fn parse(message: &str) -> Option<Self> {
        static PERIOD: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
                r"(?:(20[0-9]{2})\s*年\s*)?(1[0-2]|0?[1-9])\s*月份?|20[0-9]{2}-(?:1[0-2]|0[1-9])|(?:最近|近|过去)\s*(?:30|三十)\s*天|(?:最近|近|过去)?\s*一个月|本月|这个月|当月|本个月|月度|上个月|上月",
            )
            .unwrap()
        });
        static TOPIC: LazyLock<Regex> =
            LazyLock::new(|| Regex::new("天气|气温|降水|降雨|晴雨").unwrap());
        static TERMS: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
            r"请帮我|给我|为我|帮我|麻烦|请|查一下|查询|统计|汇总|总结|分析|生成|看看|查看|一下|用图表|图表|折线图|趋势图|趋势|展示|显示|制作|做一个|做一份|一个|一份|一张|提供|需要|我想看|我想知道|今年|天气类型分布|天气|平均气温|气温|累计降水量|降水量|降雨量|降水|降雨|晴雨天数|晴雨|情况|数据|报告|概览|报表|面板|卡片|本地|所在城市|城市|如何|怎么样|怎样|是多少|的|包括|以及|[。？！,，:：?！!、]+"
        ).unwrap()
        });
        if message.chars().count() > 100
            || !TOPIC.is_match(message)
            || [
                "对比",
                "比较",
                "预测",
                "预报",
                "未来",
                "代码",
                "模板",
                "模拟",
                "示例",
                "界面",
                "接口",
                "程序",
                "去年",
                "明年",
                "气温最高",
                "气温最低",
            ]
            .iter()
            .any(|term| message.contains(term))
        {
            return None;
        }
        let period = PERIOD.captures(message)?;
        if PERIOD.find_iter(message).nth(1).is_some() {
            return None;
        }
        let month = period
            .get(2)
            .and_then(|value| value.as_str().parse::<u8>().ok());
        let scope = match month {
            Some(number) => match period.get(1) {
                Some(year) => format!("{}-{number:02}", year.as_str()),
                None => format!("{number}月"),
            },
            None if period[0].contains('-') => period[0].to_string(),
            None if period[0].ends_with('天') || period[0].ends_with("一个月") => {
                "近30天".into()
            }
            None if period[0].starts_with('上') => "上月".to_owned(),
            None => "本月".to_owned(),
        };
        let without_date = PERIOD.replace(message, " ");
        let candidate = TERMS.replace_all(&without_date, " ");
        let trimmed = candidate.trim().trim_end_matches(['和', '与', '及']).trim();
        let city = if trimmed.is_empty() {
            String::new()
        } else {
            city_reply(trimmed)?
        };
        Some(Self {
            city,
            period: scope,
        })
    }

    pub fn submitted(request: &Request) -> Self {
        let field = |key: &str| {
            request
                .payload
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_owned()
        };
        let mut city = field("name");
        if city.is_empty() {
            city = field("city");
        }
        let period = match field("period").as_str() {
            "" | "这个月" | "当月" => "本月".into(),
            "上个月" => "上月".into(),
            other => other.to_owned(),
        };
        Self { city, period }
    }

    pub fn with_city(&self, city: &str) -> Option<Self> {
        if !self.city.is_empty() {
            return None;
        }
        Some(Self {
            city: city_reply(city)?,
            period: self.period.clone(),
        })
    }

    pub fn title(&self) -> String {
        let city = if self.city.is_empty() {
            String::new()
        } else {
            format!("{} · ", self.city)
        };
        format!("{city}{}天气统计", self.period)
    }
}

fn city_reply(value: &str) -> Option<String> {
    static CITY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:\p{Han}{2,7}|[A-Z][A-Za-z.'-]{1,18}(?: [A-Z][A-Za-z.'-]{1,18}){0,2})$")
            .unwrap()
    });
    let name = value.trim().trim_end_matches(['。', '！', '!']).trim();
    let name = name.strip_prefix("城市是").unwrap_or(name);
    let name = name
        .strip_suffix('市')
        .filter(|short| short.chars().count() >= 2)
        .unwrap_or(name);
    if !CITY.is_match(name)
        || (name.chars().count() >= 5 && name.contains(['和', '与', '或', '及']))
        || [
            "不要",
            "换个",
            "你好",
            "再见",
            "谢谢",
            "帮我",
            "生成",
            "任务",
            "清单",
            "取消",
            "停止",
            "回答",
            "进度",
            "什么",
            "怎么",
            "请",
            "返回",
            "表单",
            "重新",
            "天气",
            "提醒",
            "写",
            "解释",
            "翻译",
            "总结",
            "继续",
            "为什么",
            "更新",
            "今天",
            "明天",
            "本周",
            "查询",
            "统计",
            "打开",
            "分析",
            "月报",
            "营收",
            "监控",
            "新对话",
            "试试",
            "好的",
            "UI",
        ]
        .iter()
        .any(|word| name.contains(word))
    {
        return None;
    }
    Some(name.to_owned())
}

fn valid_city(city: &str) -> bool {
    (2..=42).contains(&city.chars().count())
        && city
            .chars()
            .filter(|character| character.is_alphabetic())
            .count()
            >= 2
        && city.chars().all(|character| {
            character.is_alphabetic() || matches!(character, ' ' | '-' | '.' | '\'')
        })
}

#[derive(Deserialize)]
struct Places {
    #[serde(default)]
    results: Vec<Place>,
}

#[derive(Deserialize)]
struct Place {
    name: String,
    latitude: f64,
    longitude: f64,
    #[serde(default)]
    country: String,
    #[serde(default)]
    admin1: String,
}

#[derive(Deserialize)]
struct Weather {
    utc_offset_seconds: i32,
    daily: Daily,
}

#[derive(Deserialize)]
struct Daily {
    time: Vec<String>,
    #[serde(default)]
    temperature_2m_max: Vec<Option<f64>>,
    #[serde(default)]
    temperature_2m_min: Vec<Option<f64>>,
    temperature_2m_mean: Vec<Option<f64>>,
    precipitation_sum: Vec<Option<f64>>,
    weather_code: Vec<Option<u8>>,
}

#[derive(Default)]
struct Summary {
    temperatures: Vec<f64>,
    extremes: BTreeMap<String, (f64, f64)>,
    precipitation: Vec<f64>,
    conditions: BTreeMap<&'static str, usize>,
}

fn condition(code: u8) -> &'static str {
    match code {
        0 | 1 => "晴或大部晴",
        2 => "多云",
        3 => "阴",
        45 | 48 => "雾",
        51..=57 => "毛毛雨",
        61..=67 | 80..=82 => "雨或阵雨",
        71..=77 | 85 | 86 => "雪或阵雪",
        95..=99 => "雷暴",
        _ => "其他",
    }
}

impl Daily {
    fn summarize(&self, start: Date, end: Date) -> Result<Summary, String> {
        let mut summary = Summary::default();
        let mut dates = (0..=(end - start).whole_days())
            .map(|offset| (start + time::Duration::days(offset)).to_string())
            .collect::<std::collections::HashSet<_>>();
        for (index, day) in self.time.iter().enumerate() {
            if !dates.remove(day) {
                continue;
            }
            if let (Some(Some(high)), Some(Some(low))) = (
                self.temperature_2m_max.get(index),
                self.temperature_2m_min.get(index),
            ) && high >= low
                && high.abs() <= 1e12
                && low.abs() <= 1e12
            {
                summary.extremes.insert(day.clone(), (*high, *low));
            }
            if let Some(Some(value)) = self.temperature_2m_mean.get(index) {
                summary.temperatures.push(*value);
            }
            if let Some(Some(value)) = self.precipitation_sum.get(index)
                && *value >= 0.
            {
                summary.precipitation.push(*value);
            }
            if let Some(Some(code)) = self.weather_code.get(index) {
                *summary.conditions.entry(condition(*code)).or_default() += 1;
            }
        }
        if summary.temperatures.is_empty()
            && summary.extremes.is_empty()
            && summary.precipitation.is_empty()
            && summary.conditions.is_empty()
        {
            return Err("天气服务暂未提供这个时段的数据，请稍后重试".into());
        }
        Ok(summary)
    }
}

fn period_range(period: &str, today: Date) -> Result<(Date, Date), String> {
    if period == "近30天" {
        return Ok((
            today
                .checked_sub(time::Duration::days(30))
                .ok_or("日期无效")?,
            today.previous_day().ok_or("日期无效")?,
        ));
    }
    let (year, month) = if matches!(period, "本月" | "上月") {
        let reference = if period == "上月" {
            today
                .replace_day(1)
                .map_err(|_| "月份无效")?
                .previous_day()
                .ok_or("月份无效")?
        } else {
            today
        };
        (reference.year(), reference.month())
    } else {
        let (year, month) = if let Some((year, month)) = period.split_once('-') {
            (year.parse::<i32>().map_err(|_| "年份无效")?, month)
        } else if let Some(month) = period.strip_suffix('月') {
            (today.year(), month)
        } else {
            return Err("统计时段需为近30天、本月、上月或 YYYY-MM".into());
        };
        let month = month
            .parse::<u8>()
            .ok()
            .and_then(|number| Month::try_from(number).ok())
            .ok_or("月份无效")?;
        (year, month)
    };
    let start = Date::from_calendar_date(year, month, 1).map_err(|_| "统计月份无效")?;
    if start >= today {
        return Err("所选月份还没有完整自然日，无法计算历史统计".into());
    }
    let end = start
        .replace_day(month.length(year))
        .map_err(|_| "日期无效")?
        .min(today.previous_day().ok_or("日期无效")?);
    Ok((start, end))
}

fn node(id: &str, parent: Option<&str>, kind: &str, props: Value) -> Value {
    json!({"id":id, "parentId":parent, "type":kind, "props":props})
}

fn child(id: &str, kind: &str, props: Value) -> Value {
    node(id, Some("weather-card"), kind, props)
}

async fn render(output: &Sender, entries: &[Value]) -> Result<(), String> {
    for entry in entries {
        output
            .send(Output::Chunk(format!("{entry}\n").into_bytes()))
            .await
            .map_err(|_| "已中断天气查询")?;
    }
    Ok(())
}

fn city_form(query: &Query) -> Vec<Value> {
    vec![
        node(
            "weather-card",
            None,
            "card",
            json!({"title":query.title(),"subtitle":"输入城市，统计已经过去的完整自然日"}),
        ),
        child(
            "city-field",
            "field",
            json!({"label":"城市","bind":"/name","inputType":"input","placeholder":"例如上海、北京或 San Jose","value":query.city}),
        ),
        child(
            "weather-alert",
            "text",
            json!({"text":"向 Open-Meteo 发送城市名与地理坐标，使用其天气模型日值。","variant":"muted"}),
        ),
        child(
            "weather-action",
            "button",
            json!({"label":"查询天气统计","actionId":"stats_weather","context":{"name":"@path:/name","period":query.period},"confirm":"向 Open-Meteo 查询该城市天气？"}),
        ),
    ]
}

fn report(place: &Place, start: Date, end: Date, stats: &Summary) -> Vec<Value> {
    let temperatures = stats.temperatures.len();
    let precipitation = stats.precipitation.len();
    let average = if temperatures > 0 {
        format!(
            "{:.1} °C",
            stats.temperatures.iter().sum::<f64>() / temperatures as f64
        )
    } else {
        "暂无".into()
    };
    let rain = if precipitation > 0 {
        format!("{:.1} mm", stats.precipitation.iter().sum::<f64>())
    } else {
        "暂无".into()
    };
    let wet_days = stats
        .precipitation
        .iter()
        .filter(|value| **value >= 0.1)
        .count();
    let wet = if precipitation > 0 {
        format!("{wet_days} 天")
    } else {
        "暂无".into()
    };
    let coded = stats.conditions.values().sum::<usize>();
    let fair = stats
        .conditions
        .get("晴或大部晴")
        .copied()
        .unwrap_or_default();
    let rainy = ["毛毛雨", "雨或阵雨", "雷暴"]
        .iter()
        .filter_map(|name| stats.conditions.get(name))
        .sum::<usize>();
    let mut rows: Vec<_> = stats
        .conditions
        .iter()
        .map(|(label, count)| {
            json!([
                label,
                format!("{count} 天"),
                format!("{:.1}%", *count as f64 * 100. / coded as f64)
            ])
        })
        .collect();
    if rows.is_empty() {
        rows.push(json!(["暂无天气分类", "—", "—"]));
    }
    let days = (end - start).whole_days() + 1;
    let label = if start.month() != end.month() {
        format!("{} · 近 {days} 天气象统计", place.name)
    } else {
        format!(
            "{} · {}年{}月天气统计",
            place.name,
            start.year(),
            start.month() as u8
        )
    };
    let pairs = stats.extremes.len();
    let trend = if pairs == 0 {
        // Use the same id to clear a previous query's chart on an in-place refresh.
        child(
            "weather-trend",
            "text",
            json!({"text":"缺少完整的日最高、最低气温，暂时无法绘制趋势。","variant":"muted"}),
        )
    } else {
        let data: Vec<_> = stats
            .extremes
            .iter()
            .map(|(day, (high, low))| json!({"label":&day[5..],"value":high,"previous":low}))
            .collect();
        child(
            "weather-trend",
            "chart",
            json!({"data":data,"chartStyle":"line","unit":"°C","legend":"日最高温","compare":"日最低温"}),
        )
    };
    let summary = if coded > 0 {
        format!(
            "晴或大部晴 {fair} 天，雨及雷暴 {rainy} 天。降水日按日降水量 ≥ 0.1 mm 统计，含降雪。"
        )
    } else {
        "天气类别暂无数据。降水日按日降水量 ≥ 0.1 mm 统计。".into()
    };
    vec![
        node(
            "weather-card",
            None,
            "card",
            json!({"title":label,"subtitle":format!("{start} 至 {end} · {} {} · 当地时间",place.country,place.admin1)}),
        ),
        child(
            "weather-alert",
            "text",
            json!({"text":format!("Open-Meteo 天气模型日值 · 高低温 {pairs}/{days} 天，均温 {temperatures} 天，降水 {precipitation} 天，天气分类 {coded} 天。缺失日期跳过。"),"variant":"muted"}),
        ),
        child(
            "weather-divider",
            "divider",
            json!({"label":"完整自然日汇总"}),
        ),
        trend,
        child("weather-metrics", "row", json!({"cols":3})),
        node(
            "weather-temperature",
            Some("weather-metrics"),
            "metric",
            json!({"label":"平均气温","value":average}),
        ),
        node(
            "weather-precipitation",
            Some("weather-metrics"),
            "metric",
            json!({"label":"累计降水","value":rain}),
        ),
        node(
            "weather-wet",
            Some("weather-metrics"),
            "metric",
            json!({"label":"降水日","value":wet}),
        ),
        child("weather-placeholder", "text", json!({"text":summary})),
        child(
            "weather-distribution",
            "table",
            json!({"columns":["天气类型","天数","占比"],"rows":rows}),
        ),
    ]
}

pub fn connect(query: Query, submission: bool) -> Connection {
    model::produce(move |output| async move {
        if !submission && query.city.is_empty() {
            return render(&output, &city_form(&query)).await;
        }
        if !valid_city(&query.city) {
            return Err("请填写有效城市名，例如上海".into());
        }
        let client = Client::builder()
            .timeout(Duration::from_secs(10))
            .redirect(Policy::none())
            .build()
            .map_err(|_| "无法创建天气连接")?;
        let _ = output
            .send(Output::Status("正在通过 Open-Meteo 匹配城市"))
            .await;
        let places = client
            .get("https://geocoding-api.open-meteo.com/v1/search")
            .query(&[
                ("name", query.city.as_str()),
                ("count", "5"),
                ("language", "zh"),
                ("format", "json"),
            ])
            .send()
            .await
            .and_then(|response| response.error_for_status())
            .map_err(|_| "城市查询暂不可用，请检查网络后重试")?
            .json::<Places>()
            .await
            .map_err(|_| "无法解析城市信息")?;
        let place = places
            .results
            .first()
            .ok_or("没有找到该城市，请尝试城市全名或英文名")?;
        let _ = output.send(Output::Status("正在获取逐日气温和降水")).await;
        let location = [
            ("latitude", place.latitude.to_string()),
            ("longitude", place.longitude.to_string()),
            (
                "daily",
                "temperature_2m_mean,temperature_2m_max,temperature_2m_min,precipitation_sum,weather_code".to_owned(),
            ),
            ("timezone", "auto".to_owned()),
        ];
        let weather = client
            .get("https://api.open-meteo.com/v1/forecast")
            .query(&location)
            .query(&[("past_days", 31), ("forecast_days", 1)])
            .send()
            .await
            .and_then(|response| response.error_for_status())
            .map_err(|_| "天气数据请求失败，请稍后重试")?
            .json::<Weather>()
            .await
            .map_err(|_| "无法解析天气日值")?;
        let today = (OffsetDateTime::now_utc()
            + time::Duration::seconds(weather.utc_offset_seconds as i64))
        .date();
        let (start, end) = period_range(&query.period, today)?;
        let daily = if (today - start).whole_days() > 31 {
            let _ = output.send(Output::Status("正在获取历史天气数据")).await;
            client
                .get("https://archive-api.open-meteo.com/v1/archive")
                .query(&location)
                .query(&[
                    ("start_date", start.to_string()),
                    ("end_date", end.to_string()),
                ])
                .send()
                .await
                .and_then(|response| response.error_for_status())
                .map_err(|_| "历史天气数据请求失败")?
                .json::<Weather>()
                .await
                .map_err(|_| "无法解析历史天气")?
                .daily
        } else {
            weather.daily
        };
        let summary = daily.summarize(start, end)?;
        if !submission {
            render(&output, &city_form(&query)).await?;
        }
        render(&output, &report(place, start, end, &summary)).await
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        runtime::{Engine, Owner, Speed, State},
        stream::{Origin, Stream},
    };

    #[test]
    fn monthly_queries_extract_only_the_location_and_period() {
        for (message, city, period) in [
            ("本月天气统计", "", "本月"),
            ("请帮我统计上海本月的天气。", "上海", "本月"),
            ("上海市这个月的天气怎么样？", "上海", "本月"),
            ("上海本月的平均气温和降水量", "上海", "本月"),
            ("请统计呼和浩特上个月天气", "呼和浩特", "上月"),
            ("统计 San Jose 2026年12月的天气", "San Jose", "2026-12"),
            ("2026-12 上海天气统计", "上海", "2026-12"),
            ("北京 2 月降雨量", "北京", "2月"),
            ("上海的天气，图表显示，一个月的", "上海", "近30天"),
            ("请帮我查询上海最近 30 天的气温折线图", "上海", "近30天"),
            ("上海过去三十天天气趋势图", "上海", "近30天"),
            ("上海近一个月气温趋势", "上海", "近30天"),
            ("近30天气温趋势", "", "近30天"),
        ] {
            let query = Query::parse(message).unwrap_or_else(|| panic!("{message}"));
            assert_eq!(query.city, city, "{message}");
            assert_eq!(query.period, period, "{message}");
        }
        for message in [
            "统计上海本月的销售额",
            "帮我写本月天气查询代码",
            "上海今日天气",
            "上海和北京本月天气对比",
            "本月和上月天气",
            "上海本月天气预报",
            "预测上海未来一个月的天气",
            "上海过去30天和本月的气温",
        ] {
            assert!(Query::parse(message).is_none(), "{message}");
        }
        let question = Query::parse("这个月的天气统计").unwrap();
        let answered = question.with_city("上海市").unwrap();
        assert_eq!(answered.city, "上海");
        assert!(answered.with_city("北京").is_none());
        for message in [
            "谢谢",
            "帮我生成任务清单",
            "2+2",
            "开始新对话",
            "what time is it",
            "https://example.test",
        ] {
            assert!(question.with_city(message).is_none(), "{message}");
        }
    }

    #[test]
    fn local_date_excludes_today_and_handles_year_and_leap_boundaries() {
        let today = Date::from_calendar_date(2026, Month::December, 22).unwrap();
        let (start, end) = period_range("本月", today).unwrap();
        assert_eq!(start.to_string(), "2026-12-01");
        assert_eq!(end.to_string(), "2026-12-21");
        assert!(period_range("本月", start).is_err());
        assert!(period_range("2027-01", today).is_err());
        assert!(period_range("2026-13", today).is_err());
        assert_eq!(period_range("2024-02", today).unwrap().1.day(), 29);
        assert_eq!(period_range("2月", today).unwrap().1.day(), 28);
        assert_eq!(
            period_range("上月", today.replace_month(Month::January).unwrap())
                .unwrap()
                .1
                .to_string(),
            "2025-12-31"
        );
    }

    #[test]
    fn rolling_temperature_chart_is_ordered_paired_and_replaced_without_stale_samples() {
        let today = Date::from_calendar_date(2024, Month::March, 1).unwrap();
        let (start, end) = period_range("近30天", today).unwrap();
        assert_eq!(start.to_string(), "2024-01-31");
        assert_eq!(end.to_string(), "2024-02-29");
        let (start, end) = period_range(
            "近30天",
            Date::from_calendar_date(2027, Month::January, 10).unwrap(),
        )
        .unwrap();
        assert_eq!(start.to_string(), "2026-12-11");
        assert_eq!(end.to_string(), "2027-01-09");
        let mut daily:Daily=serde_json::from_value(json!({
            "time":["2027-01-09","2027-01-10","2026-12-11","2026-12-11","2027-01-01","2026-12-24","2026-12-21"],
            "temperature_2m_max":[8,9,2,12,null,1,4],
            "temperature_2m_min":[-2,0,-3,8,-7,2],
            "temperature_2m_mean":[4],"weather_code":[],"precipitation_sum":[]
        })).unwrap();
        let place = Place {
            name: "上海".into(),
            latitude: 31.2,
            longitude: 121.5,
            country: "中国".into(),
            admin1: "上海市".into(),
        };
        let mut stream = Stream::default();
        for iteration in 0..2 {
            let summary = daily.summarize(start, end).unwrap();
            for node in report(&place, start, end, &summary) {
                stream.append(&node.to_string(), Origin::Agent);
            }
            let data = &stream.forest.nodes["weather-trend"];
            if iteration == 0 {
                assert_eq!(
                    data.props["data"],
                    json!([{"label":"12-11","value":2.,"previous":-3.},{"label":"01-09","value":8.,"previous":-2.}])
                );
                assert!(
                    stream.forest.nodes["weather-alert"]
                        .text("text")
                        .contains("2/30")
                );
            } else {
                assert!(data.array("data").is_empty());
                assert!(!data.text("text").is_empty());
            }
            assert_eq!(stream.trace.errors, 0);
            assert_eq!(stream.forest.visible_count(), 10);
            daily.temperature_2m_min.clear();
        }
    }

    #[test]
    fn nulls_duplicates_future_dates_and_malformed_dates_do_not_bias_statistics() {
        let daily: Daily = serde_json::from_value(json!({
            "time":["2026-12-01","2026-12-02","2026-12-03","2026-12-03","2026-12-04","2026-12-05","2026-12-02a"],
            "temperature_2m_mean":[10.0,null,14.0,100.0,null,100.0,500.0],
            "precipitation_sum":[0.0,0.1,1.5,100.0,null,100.0,99.0],
            "weather_code":[1,61,71,99,null,95,95]
        })).unwrap();
        let today = Date::from_calendar_date(2026, Month::December, 5).unwrap();
        let (start, end) = period_range("本月", today).unwrap();
        let stats = daily.summarize(start, end).unwrap();
        assert_eq!(stats.temperatures, [10., 14.]);
        assert_eq!(stats.precipitation, [0., 0.1, 1.5]);
        assert_eq!(stats.conditions.len(), 3);
        let place = Place {
            name: "上海".into(),
            latitude: 31.2,
            longitude: 121.5,
            country: "中国".into(),
            admin1: "上海市".into(),
        };
        let mut stream = Stream::default();
        for _ in 0..2 {
            for node in report(&place, start, end, &stats) {
                stream.append(&node.to_string(), Origin::Action);
            }
            assert_eq!(stream.trace.errors, 0);
            assert_eq!(stream.forest.visible_count(), 10);
            assert_eq!(
                stream.forest.nodes["weather-trend"].kind,
                crate::protocol::Kind::Text
            );
        }
        let nodes = &stream.forest.nodes;
        assert_eq!(nodes["weather-temperature"].text("value"), "12.0 °C");
        assert_eq!(nodes["weather-precipitation"].text("value"), "1.6 mm");
        assert_eq!(nodes["weather-wet"].text("value"), "2 天");
        assert!(
            nodes["weather-placeholder"]
                .text("text")
                .contains("晴或大部晴 1 天，雨及雷暴 1 天")
        );
        assert!(
            daily
                .summarize(today.next_day().unwrap(), today.next_day().unwrap())
                .is_err()
        );
    }

    #[test]
    fn city_form_confirms_and_recovers_from_a_failed_lookup_without_losing_the_city() {
        let mut engine = Engine::demo(7, Speed::Instant);
        engine.interrupt();
        for node in city_form(&Query::parse("本月天气统计").unwrap()) {
            engine.stream.append(&node.to_string(), Origin::Agent);
        }
        engine.stream.model.0.insert("/name".into(), json!("上海"));
        engine.action("weather-action").unwrap();
        assert!(engine.busy.is_none());
        let request = engine.confirmation.as_ref().unwrap();
        assert!(request.confirm.contains("Open-Meteo"));
        assert_eq!(
            Query::submitted(request),
            Query {
                city: "上海".into(),
                period: "本月".into()
            }
        );
        let request_id = request.request_id;
        engine.confirm();
        assert!(engine.action("weather-action").is_err());
        let epoch = engine
            .begin_external(Owner::Demo, "", false, Some(request_id))
            .unwrap();
        engine.end_external(epoch, false, "网络中断").unwrap();
        assert_eq!(engine.state, State::Failed);
        assert!(engine.busy.is_none());
        engine.action("weather-action").unwrap();
        assert_eq!(engine.confirmation.unwrap().payload["name"], "上海");
    }
}
