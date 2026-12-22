//! Generating from a database a container test started.

use std::path::{Path, PathBuf};
use std::process::Command;

/// What `generate` wrote for the server at `url`: the source of its
/// generated entities, which must also parse as Rust.
pub fn generate(engine: &str, url: &str) -> String {
    let out: PathBuf =
        std::env::temp_dir().join(format!("rupa-schema-tests-{}-{engine}", std::process::id()));
    let source = run_generator(engine, url, &out);

    std::fs::remove_dir_all(&out).expect("remove the generated directory");
    syn::parse_file(&source).expect("the generated source parses");

    source
}

/// Runs `generate` for the server at `url` with `OUT_DIR` set to `out`, and
/// reads what it wrote, failing with its output if it failed.
fn run_generator(engine: &str, url: &str, out: &Path) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_generate"))
        .args([engine, url])
        .env("OUT_DIR", out)
        .output()
        .expect("run the generator");

    assert!(
        output.status.success(),
        "the generator failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    std::fs::read_to_string(out.join("rupa-schema/generated.rs"))
        .expect("the generator wrote its source")
}

/// Asserts that `source` has every one of `expected`.
pub fn assert_has(source: &str, expected: &[&str]) {
    for text in expected {
        assert!(source.contains(text), "`{text}` is missing from:\n{source}");
    }
}
