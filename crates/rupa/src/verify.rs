//! [`verify!`](crate::verify): renders every statement a repository builds
//! once, for every dialect, in a test.

use rupa_core::dialect::{Dialect, MySql, Postgres, Sqlite};
use rupa_core::prepared::StaticStatement;

/// The dialects [`verify!`](crate::verify) renders for unless it is given
/// others: every SQL dialect.
pub const SQL_DIALECTS: [&dyn Dialect; 3] = [&Postgres, &MySql, &Sqlite];

/// Builds each of `statements`, the statements built once of `repository`
/// by method, and renders it for each of `dialects`.
///
/// # Panics
///
/// If one can't run or render, listing every one that can't and why: what
/// its first call would fail with.
pub fn verify(
    repository: &str,
    statements: &[(&str, &dyn StaticStatement)],
    dialects: &[&dyn Dialect],
) {
    let mut failures = Vec::new();

    for (method, statement) in statements {
        let statement = match statement.statement() {
            Ok(statement) => statement,
            Err(error) => {
                failures.push(format!("  {repository}::{method}: {error}"));

                continue;
            }
        };

        for dialect in dialects {
            if let Err(error) = rupa_sql::prepare(statement, *dialect) {
                failures.push(format!(
                    "  {repository}::{method} on {}: {error}",
                    dialect.id().as_str()
                ));
            }
        }
    }

    assert!(
        failures.is_empty(),
        "statements of {repository} that can't run:\n{}",
        failures.join("\n")
    );
}
