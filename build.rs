use sha2::{Digest, Sha256};
use std::{fmt::Write, fs, path::Path};

fn collect_files(dir: &Path, files: &mut Vec<String>, rust_only: bool) {
    for entry in fs::read_dir(dir).expect("read build inputs") {
        let entry = entry.expect("read input file");
        let path = entry.path();
        let kind = entry.file_type().expect("input file type");
        if kind.is_dir() {
            collect_files(&path, files, rust_only);
        } else if kind.is_file() && (!rust_only || path.extension().is_some_and(|ext| ext == "rs"))
        {
            files.push(path.to_str().expect("UTF-8 source path").replace('\\', "/"));
        }
    }
}

// Keep in sync with scripts/build_identity.py. The fingerprint is independent
// of absolute paths and mtimes, including for two builds of the same version.
fn source_fingerprint() -> String {
    let mut files = vec![
        "Cargo.lock".to_owned(),
        "Cargo.toml".to_owned(),
        "build.rs".to_owned(),
        "LICENSE".to_owned(),
        "plugins/starter.convo.json".to_owned(),
        "plugins/personal.convo.json".to_owned(),
    ];
    for path in &files {
        println!("cargo:rerun-if-changed={path}");
    }
    for (dir, rust_only) in [("src", true), ("assets", false)] {
        println!("cargo:rerun-if-changed={dir}");
        collect_files(Path::new(dir), &mut files, rust_only);
    }
    files.sort();
    let mut digest = Sha256::new();
    for name in files {
        digest.update(name.as_bytes());
        digest.update([0]);
        digest.update(Sha256::digest(fs::read(name).expect("read source input")));
    }
    let mut out = String::from("sha256:");
    for byte in digest.finalize() {
        write!(&mut out, "{byte:02x}").unwrap();
    }
    out
}

fn main() {
    println!("cargo:rustc-env=CONVO_FINGERPRINT={}", source_fingerprint());
    println!(
        "cargo:rustc-env=CONVO_TARGET={}",
        std::env::var("TARGET").unwrap()
    );
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // Avoid a different PE timestamp and checksum on every GNU relink.
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
            println!("cargo:rustc-link-arg-bin=convo=-Wl,--no-insert-timestamp");
        }
        embed_resource::compile(
            "assets/convo.rc",
            embed_resource::ParamsIncludeDirs(["assets"]),
        )
        .manifest_required()
        .expect("Windows application resources");
    }
}
