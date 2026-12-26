//! The records of statements, and of what is observed around them.

use std::future;
use std::pin::pin;

use super::capture::logged_during;
use super::expected::{ELAPSED, assert_hidden, ends, logged};
use crate::dialect::DialectId;
use crate::exec::ExecError;
use crate::observe::event::{End, Event};
use crate::observe::records::Records;
use crate::observe::signals::emit;
use crate::observe::test_support::{Refused, info, poll};
use crate::observe::{Slow, SqlText, TransactionGuard, awaited, now};

const SQL: SqlText<'_> = SqlText::Fixed("SELECT $1");
/// The fields every statement record on [`SQL`] starts with.
const FIELDS: &str =
    r#"db.system.name="postgresql" db.operation.name="raw" db.query.text="SELECT $1""#;

fn statement(end: End) -> Event<'static> {
    Event::Statement {
        info: info(SQL),
        end,
        elapsed: ELAPSED,
        slow: false,
    }
}

fn slow_statement(end: End) -> Event<'static> {
    let mut event = statement(end);

    if let Event::Statement { slow, .. } = &mut event {
        *slow = true;
    }

    event
}

#[test]
fn a_statement_is_one_record_with_its_fields() {
    let kind = Refused.kind();
    let cases = [
        (
            statement(End::Succeeded),
            log::Level::Debug,
            "raw on postgresql took 1.5s",
            r#"outcome="succeeded" elapsed_seconds=1.5 slow=false"#,
        ),
        (
            slow_statement(End::Succeeded),
            log::Level::Warn,
            "slow raw on postgresql took 1.5s",
            r#"outcome="succeeded" elapsed_seconds=1.5 slow=true"#,
        ),
        (
            statement(End::Failed(kind)),
            log::Level::Warn,
            "raw on postgresql failed after 1.5s (Constraint(Unique))",
            r#"outcome="failed" error.type=Constraint(Unique) elapsed_seconds=1.5 slow=false"#,
        ),
        (
            statement(End::Cancelled),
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

    assert_eq!(
        ends(&records),
        [
            (log::Level::Warn, "rupa::statement"),
            (log::Level::Debug, "rupa::statement"),
            (log::Level::Debug, "rupa::transaction"),
        ]
    );
    assert!(records[1].text.contains(r#"outcome="cancelled""#));
    assert!(records[2].text.contains(r#"outcome="committed""#));

    assert_hidden(&records);
}
