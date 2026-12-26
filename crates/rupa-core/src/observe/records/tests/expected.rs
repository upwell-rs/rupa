//! What the records of these tests should hold, and what they must not.

use std::time::Duration;

use log::Level;

use super::capture::Logged;

/// How long the observed work of these tests took.
pub(super) const ELAPSED: Duration = Duration::from_millis(1500);
/// What the errors, statements, scripts and schema changes of these tests
/// hold, which no record of observed work may.
pub(super) const SECRETS: [&str; 5] = [
    "ada@example.org",
    "already exists",
    "made_at_run_time",
    "SELECT",
    "db.query.text",
];

/// A record as the logger should get it.
pub(super) fn logged(level: Level, target: &str, text: String) -> Logged {
    Logged {
        level,
        target: target.to_owned(),
        text,
    }
}

/// The level and target of each record.
pub(super) fn ends(records: &[Logged]) -> Vec<(Level, &str)> {
    records
        .iter()
        .map(|record| (record.level, record.target.as_str()))
        .collect()
}

/// Asserts that no record holds one of [`SECRETS`].
pub(super) fn assert_hidden(records: &[Logged]) {
    for record in records {
        for secret in SECRETS {
            assert!(!record.text.contains(secret), "{secret} in {}", record.text);
        }
    }
}
