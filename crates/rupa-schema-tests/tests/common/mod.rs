//! Generating from a database a container test started.

use std::path::PathBuf;
use std::process::Command;

/// What `generate` wrote for the server at `url`: the source of its
/// generated entities, which must also parse as Rust.
pub fn generate(engine: &str, url: &str) -> String {
    let out: PathBuf =
        std::env::temp_dir().join(format!("rupa-schema-tests-{}-{engine}", std::process::id()));
    let output = Command::new(env!("CARGO_BIN_EXE_generate"))
        .args([engine, url])
        .env("OUT_DIR", &out)
        .output()
        .expect("run the generator");

    assert!(
        output.status.success(),
        "the generator failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let source = std::fs::read_to_string(out.join("rupa-schema/generated.rs"))
        .expect("the generator wrote its source");

    std::fs::remove_dir_all(&out).expect("remove the generated directory");
    syn::parse_file(&source).expect("the generated source parses");

    source
}

/// Asserts that `source` has every one of `expected`.
pub fn assert_has(source: &str, expected: &[&str]) {
    for text in expected {
        assert!(source.contains(text), "`{text}` is missing from:\n{source}");
    }
}
