//! The `log` records, seen by a small logger.

mod capture;
mod observations;
mod transactions;
mod work;

use std::time::Duration;

use log::Level;

use capture::Logged;

const ELAPSED: Duration = Duration::from_millis(1500);
/// What the errors, statements, scripts and schema changes of these tests
/// hold, which no record of observed work may.
const SECRETS: [&str; 5] = [
    "ada@example.org",
    "already exists",
    "made_at_run_time",
    "SELECT",
    "db.query.text",
];

fn logged(level: Level, target: &str, text: String) -> Logged {
    Logged {
        level,
        target: target.to_owned(),
        text,
    }
}

/// The level and target of each record.
fn ends(records: &[Logged]) -> Vec<(Level, &str)> {
    records
        .iter()
        .map(|record| (record.level, record.target.as_str()))
        .collect()
}

/// Asserts that no record holds one of [`SECRETS`].
fn assert_hidden(records: &[Logged]) {
    for record in records {
        for secret in SECRETS {
            assert!(!record.text.contains(secret), "{secret} in {}", record.text);
        }
    }
}
