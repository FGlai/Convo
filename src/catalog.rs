//! The same templates and example streams are used by the gallery and contract tests.
use serde::Deserialize;
use serde_json::{Map, Value};
use std::sync::LazyLock;

use crate::protocol::Kind;

#[derive(Deserialize, Debug, Clone)]
pub struct Template {
    #[serde(rename = "type")]
    pub kind: Kind,
    pub name: String,
    pub group: String,
    pub icon: String,
    pub props: Map<String, Value>,
}

#[derive(Deserialize, Debug)]
pub struct Scene {
    pub id: String,
    pub label: String,
    pub icon: String,
    pub initial: Map<String, Value>,
}

impl Scene {
    pub fn ndjson(&self) -> &'static str {
        match self.id.as_str() {
            "revenue" => include_str!("../assets/scenes/revenue.ndjson"),
            "persona" => include_str!("../assets/scenes/persona.ndjson"),
            "tasks" => include_str!("../assets/scenes/tasks.ndjson"),
            "subscribe" => include_str!("../assets/scenes/subscribe.ndjson"),
            "monitor" => include_str!("../assets/scenes/monitor.ndjson"),
            "travel" => include_str!("../assets/scenes/travel.ndjson"),
            "meeting" => include_str!("../assets/scenes/meeting.ndjson"),
            "blank" => "",
            _ => unreachable!("scene manifest must have an embedded stream"),
        }
    }
}

pub static SCENES: LazyLock<Vec<Scene>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../assets/scenes.json")).expect("built-in scenes")
});
pub static CATALOG: LazyLock<Vec<Template>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../assets/components.json")).expect("component catalog")
});
