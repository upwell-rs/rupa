//! Assertions the tests of the crate share.

/// Panics unless `source` has each of `expected`.
#[track_caller]
pub(crate) fn assert_contains(source: &str, expected: &[impl AsRef<str>]) {
    for part in expected.iter().map(AsRef::as_ref) {
        assert!(source.contains(part), "missing {part:?} in:\n{source}");
    }
}
