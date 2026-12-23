use convo::{
    stream::{Origin, Stream},
    templates::{Library, MAX_TEMPLATE_BYTES},
};
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Temp(std::path::PathBuf);
impl Temp {
    fn unique() -> Self {
        static NUMBER: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "convo-templates-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NUMBER.fetch_add(1, Ordering::SeqCst)
        );
        Self(std::env::temp_dir().join(name))
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        if let Ok(files) = fs::read_dir(&self.0) {
            for item in files.flatten() {
                fs::remove_file(item.path()).unwrap();
            }
            fs::remove_dir(&self.0).unwrap();
        }
    }
}
const SAMPLE: &str = r#"{"id":"field","parentId":"box","type":"field","props":{"label":"说明","bind":"/notes"}}
{"id":"box","type":"card","props":{"title":"我的卡片"}}
{"id":"btn","parentId":"box","type":"button","props":{"label":"提交","actionId":"echo","context":{"x":"@path:/notes"}}}"#;

#[test]
fn edited_templates_reload_and_keep_controls_even_on_id_collision() {
    let temp = Temp::unique();
    let mut lib = Library::open(temp.0.clone());
    assert!(!temp.0.exists());
    lib.save("客户表单 1", SAMPLE).unwrap();
    assert!(
        lib.save("客户表单 1", include_str!("../examples/tool-form.ndjson"))
            .is_err()
    );
    let lib = Library::open(temp.0.clone());
    assert_eq!(lib.entries.len(), 1);
    let template = &lib.entries[0];
    let mut s = Stream::default();
    for i in 1..=4 {
        let generated = template.instantiate(&s.forest);
        s.append(&generated, Origin::Editor);
        assert_eq!(s.trace.errors, 0);
        assert_eq!(s.forest.visible_count(), i * 3);
        let root = s.forest.roots().last().unwrap();
        let children = s.forest.children(root);
        assert_eq!(children.len(), 2);
        assert_eq!(
            s.forest.nodes[&children[1]].props["context"]["x"],
            "@path:/notes"
        );
        s.model
            .set("/notes", serde_json::json!("不能保存到模板的草稿"));
    }
    assert!(
        !fs::read_to_string(temp.0.join("客户表单 1.ndjson"))
            .unwrap()
            .contains("不能保存到模板的草稿")
    );
}

#[test]
fn template_paths_and_contents_are_checked_before_disk_writes() {
    let temp = Temp::unique();
    let mut lib = Library::open(temp.0.clone());
    for name in [
        "..", "a/b", "a\\b", "C:bad", "NUL", "CON", "Lpt9", "COM1", ".sys", "", "   ",
    ] {
        assert!(lib.save(name, SAMPLE).is_err(), "{name}");
    }
    for raw in [
        "".to_owned(),
        " ".repeat(MAX_TEMPLATE_BYTES + 1),
        "{bad}".to_owned(),
        r#"{"id":"a","type":"unsafe","props":{}}"#.into(),
        SAMPLE.lines().next().unwrap().into(),
        format!("{SAMPLE}\n{SAMPLE}"),
    ] {
        assert!(lib.save("invalid", &raw).is_err())
    }
    assert!(!temp.0.exists());
}

#[test]
fn manually_added_files_refresh_and_corrupt_templates_are_isolated() {
    let temp = Temp::unique();
    let mut lib = Library::open(temp.0.clone());
    lib.save("demo", SAMPLE).unwrap();
    fs::write(
        temp.0.join("other.ndjson"),
        include_str!("../examples/tool-form.ndjson"),
    )
    .unwrap();
    fs::write(temp.0.join("broken.ndjson"), b"\xff").unwrap();
    fs::write(temp.0.join("not-template.json"), b"not a template").unwrap();
    lib.refresh();
    assert_eq!(lib.entries.len(), 2);
    assert_eq!(lib.skipped, 1);
    assert_eq!(lib.entries[1].name, "other");
}
