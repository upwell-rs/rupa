//! The `log` records, seen by a small logger.

mod capture;
mod work;

use std::future;
use std::pin::pin;
use std::time::Duration;

use capture::{Logged, logged_during};

use super::*;
use crate::exec::ExecError;
use crate::observe::event::TransactionEnd;
use crate::observe::signals::emit;
use crate::observe::test_support::{Refused, info, poll};
use crate::observe::{Slow, SqlText, TransactionGuard, awaited, now};

const SQL: SqlText<'_> = SqlText::Fixed("SELECT $1");
const ELAPSED: Duration = Duration::from_millis(1500);
/// The fields every statement record on [`SQL`] starts with.
const FIELDS: &str =
    r#"db.system.name="postgresql" db.operation.name="raw" db.query.text="SELECT $1""#;

fn statement(end: End, slow: bool) -> Event<'static> {
    Event::Statement {
        info: info(SQL),
        end,
        elapsed: ELAPSED,
        slow,
    }
}

fn logged(level: log::Level, target: &str, text: String) -> Logged {
    Logged {
        level,
        target: target.to_owned(),
        text,
    }
}

#[test]
fn a_statement_is_one_record_with_its_fields() {
    let kind = Refused.kind();
    let cases = [
        (
            statement(End::Succeeded, false),
            log::Level::Debug,
            "raw on postgresql took 1.5s",
            r#"outcome="succeeded" elapsed_seconds=1.5 slow=false"#,
        ),
        (
            statement(End::Succeeded, true),
            log::Level::Warn,
            "slow raw on postgresql took 1.5s",
            r#"outcome="succeeded" elapsed_seconds=1.5 slow=true"#,
        ),
        (
            statement(End::Failed(kind), false),
            log::Level::Warn,
            "raw on postgresql failed after 1.5s (Constraint(Unique))",
            r#"outcome="failed" error.type=Constraint(Unique) elapsed_seconds=1.5 slow=false"#,
        ),
        (
            statement(End::Cancelled, false),
            log::Level::Debug,
            "raw on postgresql cancelled after 1.5s",
            r#"outcome="cancelled" elapsed_seconds=1.5 slow=false"#,
        ),
    ];

    for (event, level, message, rest) in cases {
        let records = logged_during(|| emit::<Records>(&event));
        let text = format!("{message}: SELECT $1 {FIELDS} {rest}");

        assert_eq!(records, [logged(level, "rupa::statement", text)]);
    }
}

#[test]
fn a_transaction_is_one_record_and_a_warning_only_if_a_step_failed() {
    let failed = TransactionEnd::Failed {
        step: TransactionStep::Commit,
        kind: Refused.kind(),
    };
    let cases = [
        (
            (1, TransactionEnd::RolledBack),
            log::Level::Debug,
            concat!(
                "savepoint 1 on sqlite rolled_back after 1.5s",
                r#" db.system.name="sqlite" depth=1 outcome="rolled_back" elapsed_seconds=1.5"#,
            ),
        ),
        (
            (0, failed),
            log::Level::Warn,
            concat!(
                "transaction on sqlite failed to commit after 1.5s (Constraint(Unique))",
                r#" db.system.name="sqlite" depth=0 outcome="failed" failed_step="commit""#,
                " error.type=Constraint(Unique) elapsed_seconds=1.5",
            ),
        ),
    ];

    for ((depth, end), level, text) in cases {
        let event = Event::Transaction {
            dialect: DialectId::Sqlite,
            depth,
            end,
            elapsed: ELAPSED,
        };
        let records = logged_during(|| emit::<Records>(&event));

        assert_eq!(
            records,
            [logged(level, "rupa::transaction", text.to_owned())]
        );
    }
}

#[test]
fn observations_are_logged_without_values_or_run_time_text() {
    let records = logged_during(|| {
        let mut transaction = TransactionGuard::open(DialectId::Postgres, 0);

        transaction.within(|| {
            let refused = now(info(SqlText::Runtime), Slow::default(), || {
                Err::<(), _>(Refused)
            });

            assert!(refused.is_err());
        });

        {
            let mut cancelled = pin!(awaited(
                info(SqlText::Runtime),
                Slow::default(),
                future::pending::<Result<(), Refused>>(),
            ));

            assert!(poll(cancelled.as_mut()).is_pending());
        }

        transaction.committed();
    });

    let seen: Vec<_> = records
        .iter()
        .map(|record| (record.level, record.target.as_str()))
        .collect();

    assert_eq!(
        seen,
        [
            (log::Level::Warn, "rupa::statement"),
            (log::Level::Debug, "rupa::statement"),
            (log::Level::Debug, "rupa::transaction"),
        ]
    );
    assert!(records[1].text.contains(r#"outcome="cancelled""#));
    assert!(records[2].text.contains(r#"outcome="committed""#));

    for record in &records {
        for hidden in [
            "ada@example.org",
            "already exists",
            "SELECT",
            "db.query.text",
        ] {
            assert!(!record.text.contains(hidden), "{hidden} in {}", record.text);
        }
    }
}
