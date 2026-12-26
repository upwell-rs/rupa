//! Tests of the executor.

use super::*;

#[test]
fn with_slow_statement_sets_the_threshold() {
    let threshold = Duration::from_millis(200);
    let exec = SqliteExecutor::open_in_memory().expect("open");

    let set = SqliteExecutor::open_in_memory()
        .expect("open")
        .with_slow_statement(threshold);

    assert_eq!(exec.slow, Slow::default());
    assert_eq!(set.slow, Slow::from(Some(threshold)));
}
