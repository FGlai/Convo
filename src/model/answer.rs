use serde_json::Value;

#[derive(Default)]
pub(crate) struct Answer {
    delivered: bool,
    pending_prefix: String,
    in_node: bool,
    plain: bool,
}

impl Answer {
    pub(crate) fn has_output(&self) -> bool {
        self.delivered
    }

    pub(crate) fn content(&mut self, part: &str) -> Result<Option<String>, String> {
        let mut output = String::new();
        for chunk in part.split_inclusive('\n') {
            if self.in_node {
                output.push_str(chunk);
            } else if self.plain {
                push_text(&mut output, chunk);
            } else {
                self.pending_prefix.push_str(chunk);
                let body = self
                    .pending_prefix
                    .trim_start_matches('\u{feff}')
                    .trim_start();
                if body.starts_with('{') {
                    output.push_str(body);
                    self.in_node = true;
                    self.pending_prefix.clear();
                } else if !body.is_empty()
                    && !body.starts_with('`')
                    && !matches!(body.trim(), "json" | "ndjson")
                {
                    let id = uuid::Uuid::new_v4().simple();
                    output.push_str(&format!(r#"{{"id":"reply-{id}","parentId":null,"type":"text","props":{{"variant":"agent","text":""#));
                    push_text(&mut output, body);
                    self.plain = true;
                    self.pending_prefix.clear();
                } else if self.pending_prefix.len() > crate::stream::MAX_LINE {
                    return Err("响应缺少可显示的文字或节点".to_owned());
                }
            }
            if chunk.ends_with('\n') {
                if self.plain {
                    output.push_str("\"}}\n");
                    self.plain = false;
                }
                self.pending_prefix.clear();
                self.in_node = false;
            }
        }
        self.delivered |= !output.is_empty();
        Ok((!output.is_empty()).then_some(output))
    }

    pub(crate) fn finish(&mut self) -> Option<String> {
        std::mem::take(&mut self.plain).then(|| "\"}}\n".into())
    }
}

fn push_text(output: &mut String, text: &str) {
    let encoded = Value::String(text.trim_end_matches(['\r', '\n']).to_owned()).to_string();
    output.push_str(&encoded[1..encoded.len() - 1]);
}
