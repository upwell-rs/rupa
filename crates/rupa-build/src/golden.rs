//! Generated source pinned in `tests/generated/`, where an integration test
//! also compiles it against `rupa`.

use std::path::PathBuf;

/// Compares `actual` with `tests/generated/<name>.rs`. With `RUPA_BLESS` set,
/// writes `actual` there instead.
pub(crate) fn check(name: &str, actual: &str) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/generated")
        .join(format!("{name}.rs"));

    if std::env::var_os("RUPA_BLESS").is_some() {
        std::fs::write(&path, actual).expect("write the pinned source");

        return;
    }

    let expected = std::fs::read_to_string(&path).unwrap_or_default();

    assert!(
        expected == actual,
        "{} differs from the generated source; rerun with RUPA_BLESS=1 to update it, \
         then review the diff.\n--- generated ---\n{actual}",
        path.display()
    );
}
