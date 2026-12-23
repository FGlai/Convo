//! Only a direct request from the person at the keyboard can start a new
//! design. Never infer permission from model text, embedded data or actions.
use regex::Regex;
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageEdit {
    Continue,
    Clear,
    Redesign,
}

impl PageEdit {
    pub fn from_prompt(prompt: &str) -> Self {
        // Match the object of the instruction. "清空报表里的得分" and
        // "重新设计科目选项" are edits to a field, not to the whole page.
        const START: &str = r"^(?:请|麻烦|你|帮我|给我|先|把|将|从头|全部|彻底)*";
        const PAGE: &str = r"(?:这个|这张|这份|整个|当前的?|原来的?|之前的?)?(?:报表|表格|页面|表单|画布|界面|面板|本页)";
        const CLEAR: &str = r"(?:清空|清除|清掉)";
        const REDO: &str = r"(?:重新设计|重新生成|重做|重建|重构|重新做|重新创建|重新开始)";
        static CLEAR_PAGE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(&format!(
                r"{START}(?:{CLEAR}(?:一下)?{PAGE}|{PAGE}(?:全部|先)?{CLEAR})(?:一下)?"
            ))
            .unwrap()
        });
        static AFTER_CLEAR: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(&format!(
                r"^(?:[。，,、：:！!；;.]|以后|后|然后|并且|接着|再|并|从头|帮我)*{REDO}"
            ))
            .unwrap()
        });
        static REDESIGN_PAGE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(&format!(
                r"{START}(?:{REDO}(?:一下|一份|一个|一张)?{PAGE}|{PAGE}(?:全部|从头)?{REDO})(?:一下)?"
            )).unwrap()
        });
        let compact: String = prompt
            .trim()
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        let punctuation = ['。', '，', ',', '、', '：', ':', '！', '!', '；', ';', '.'];
        let input = compact.trim_end_matches(punctuation);
        if input.ends_with(['?', '？', '吗', '么']) {
            return Self::Continue;
        }
        if let Some(m) = CLEAR_PAGE.find(input) {
            let tail = &input[m.end()..];
            if tail.is_empty() {
                return Self::Clear;
            }
            if AFTER_CLEAR.is_match(tail) {
                return Self::Redesign;
            }
        }
        if let Some(m) = REDESIGN_PAGE.find(input) {
            let tail = &input[m.end()..];
            if tail.is_empty() || tail.starts_with(punctuation) {
                return Self::Redesign;
            }
        }
        Self::Continue
    }
}

#[cfg(test)]
mod tests {
    use super::PageEdit;

    #[test]
    fn whole_report_requests_are_distinct_from_field_edits_and_questions() {
        for prompt in [
            "先清空这个报表重新设计",
            "先把这个报表清空，然后重新设计",
            "请重新设计本页：增加学生信息",
            "当前页面从头重做",
            "重做这张表格",
            "清空这份报表后，帮我重新设计，增加学生档案",
            "把当前表单全部清空再重做",
            "重新设计一下整个界面。",
        ] {
            assert_eq!(
                PageEdit::from_prompt(prompt),
                PageEdit::Redesign,
                "{prompt}"
            );
        }
        assert_eq!(PageEdit::from_prompt("清空画布。"), PageEdit::Clear);
        for prompt in [
            "清空这个报表中的分数",
            "清空表单后保留学校和班级",
            "重新设计科目选项",
            "重新设计这个报表里的备注",
            "不要清空这个报表重新设计",
            "如何清空报表？",
            "先清空这个报表重新设计吗？",
            "清空报表，先不要重新设计",
            "清空报表成绩再重新设计",
            "增加学生信息",
            "告诉我“清空这个报表重新设计”的含义",
            "删除历史记录",
            "清空数据库",
        ] {
            assert_eq!(
                PageEdit::from_prompt(prompt),
                PageEdit::Continue,
                "{prompt}"
            );
        }
    }
}
