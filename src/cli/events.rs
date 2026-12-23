use super::Kind;
use serde_json::Value;

#[derive(Default)]
pub(super) struct Decoder {
    pub(super) answer: crate::model::Answer,
    partial: bool,
}

impl Decoder {
    pub(super) fn has_output(&self) -> bool {
        self.answer.has_output()
    }

    pub(super) fn decode(&mut self, kind: Kind, buffer: &[u8]) -> Result<Option<String>, String> {
        let raw = std::str::from_utf8(buffer).map_err(|_| "CLI 输出需要 UTF-8 编码")?;
        if kind == Kind::Ollama {
            return self.answer.content(raw);
        }
        let Ok(event) = serde_json::from_str::<Value>(raw.trim_start_matches('\u{feff}')) else {
            return Ok(None);
        };
        self.event(kind, &event)
    }

    pub(super) fn event(&mut self, kind: Kind, event: &Value) -> Result<Option<String>, String> {
        let event_type = event["type"].as_str().unwrap_or_default();
        if event_type == "turn.failed"
            || event_type == "result" && (event["is_error"] == true || event["status"] == "error")
            || event_type == "error" && event["severity"] != "warning" && kind != Kind::Codex
        {
            return Err(format!(
                "{} 请求失败，请在终端检查登录状态和模型权限",
                kind.label()
            ));
        }
        let part = match (kind, event_type) {
            (Kind::Codex, "item.completed")
                if event["item"]["type"] == "agent_message"
                    && event["item"]["phase"] != "commentary" =>
            {
                event["item"]["text"]
                    .as_str()
                    .map(|text| format!("{text}\n"))
            }
            (Kind::Claude | Kind::Qwen, "stream_event")
                if event["event"]["delta"]["type"] == "text_delta" =>
            {
                self.partial = true;
                event["event"]["delta"]["text"].as_str().map(str::to_owned)
            }
            (Kind::Claude | Kind::Qwen, "assistant") => {
                if std::mem::take(&mut self.partial) {
                    return Ok(None);
                }
                let content = &event["message"]["content"];
                if let Some(blocks) = content.as_array() {
                    Some(
                        blocks
                            .iter()
                            .filter(|block| block["type"] == "text")
                            .filter_map(|block| block["text"].as_str())
                            .collect::<String>(),
                    )
                } else {
                    content.as_str().map(str::to_owned)
                }
            }
            (Kind::Claude | Kind::Qwen, "result") if !self.has_output() => {
                event["result"].as_str().map(str::to_owned)
            }
            (Kind::Gemini, "message") if event["role"] == "assistant" => {
                event["content"].as_str().map(str::to_owned)
            }
            _ => None,
        };
        match part {
            Some(text) => self.answer.content(&text),
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn forward_only_assistant_text_and_preserve_the_last_incomplete_line() {
        let mut decoder = Decoder::default();
        let event = |role: &str, content: &str| {
            json!({"type":"message","role":role,"content":content}).to_string()
        };
        for role in ["user", "tool"] {
            assert!(
                decoder
                    .decode(Kind::Gemini, event(role, "ignored").as_bytes())
                    .unwrap()
                    .is_none()
            );
        }
        for part in ["\u{feff}", "json\n", ""] {
            assert!(
                decoder
                    .decode(Kind::Gemini, event("assistant", part).as_bytes())
                    .unwrap()
                    .is_none()
            );
        }
        assert!(!decoder.has_output());
        for fragment in ["{\"id\":", "\"node\"}"] {
            let next = decoder
                .decode(Kind::Gemini, event("assistant", fragment).as_bytes())
                .unwrap();
            assert_eq!(next.as_deref(), Some(fragment));
        }
        assert!(decoder.has_output());
    }

    #[test]
    fn accept_final_only_cli_output_and_isolate_failures() {
        let mut decoder = Decoder::default();
        let final_only = json!({"type":"result","result":"{\"id\":\"one\"}"});
        let bytes = final_only.to_string();
        assert_eq!(
            decoder
                .decode(Kind::Claude, bytes.as_bytes())
                .unwrap()
                .as_deref(),
            Some("{\"id\":\"one\"}")
        );
        assert!(
            decoder
                .decode(Kind::Claude, bytes.as_bytes())
                .unwrap()
                .is_none()
        );
        for failed in [
            json!({"type":"turn.failed", "error":"must-not-leak"}),
            json!({"type":"result","is_error":true,"result":"must-not-leak"}),
        ] {
            let message = decoder
                .decode(Kind::Codex, failed.to_string().as_bytes())
                .unwrap_err();
            assert!(!message.contains("must-not-leak"));
        }
        assert!(decoder.decode(Kind::Ollama, &[0xff]).is_err());
    }
}
