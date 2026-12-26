//! What statements, the later rows of streams and transactions add to.

use std::future;
use std::time::Duration;

use super::capture::{recorded_during, series};
use crate::dialect::DialectId;
use crate::exec::ExecError as _;
use crate::observe::event::{Event, TransactionEnd};
use crate::observe::meters::count;
use crate::observe::test_support::{Refused, fail_later_fetches, info, poll};
use crate::observe::{Slow, SqlText, TransactionGuard, TransactionStep, awaited, now};

#[test]
fn a_statement_is_timed_with_its_outcome() {
    let recorded = recorded_during(|| {
        let info = info(SqlText::Fixed("SELECT $1"));
        let done = now(info, Slow::default(), || Ok::<_, Refused>(()));
        let refused = now(info, Slow::default(), || Err::<(), _>(Refused));
        let mut cancelled = Box::pin(awaited(
            info,
            Slow::default(),
            future::pending::<Result<(), Refused>>(),
        ));

        assert!(done.is_ok() && refused.is_err());
        assert!(poll(cancelled.as_mut()).is_pending());
    });

    assert_eq!(
        series(&recorded),
        ["succeeded", "failed", "cancelled"].map(|outcome| format!(
            "histogram rupa_statement_duration_seconds{{dialect=\"postgresql\",operation=\"raw\",outcome=\"{outcome}\"}}"
        ))
    );
}

#[test]
fn a_future_that_was_never_polled_counts_nothing() {
    let recorded = recorded_during(|| {
        let _unpolled = awaited(
            info(SqlText::Runtime),
            Slow::default(),
            future::pending::<Result<(), Refused>>(),
        );
    });

    assert!(recorded.is_empty(), "{recorded:?}");
}

#[test]
fn a_stream_that_fails_later_is_counted_once() {
    let recorded = recorded_during(fail_later_fetches);
    let failure = (
        r#"counter rupa_fetch_failures_total{dialect="postgresql",operation="raw"}"#.to_owned(),
        1.0,
    );

    assert_eq!(recorded, [failure.clone(), failure]);
}

/// The two series of a transaction that ended, and what is added to them.
fn transaction(kind: &str, outcome: &str, failed_step: &str) -> [(String, f64); 2] {
    let labels = format!(r#"dialect="sqlite",kind="{kind}",outcome="{outcome}""#);

    [
        (
            format!(r#"counter rupa_transactions_total{{{labels},failed_step="{failed_step}"}}"#),
            1.0,
        ),
        (
            format!("histogram rupa_transaction_duration_seconds{{{labels}}}"),
            1.5,
        ),
    ]
}

#[test]
fn a_transaction_is_counted_and_timed_with_its_end() {
    let kind = Refused.kind();
    let failed = |step| TransactionEnd::Failed { step, kind };

    for (end, outcome, failed_step) in [
        (TransactionEnd::Committed, "committed", "none"),
        (TransactionEnd::RolledBack, "rolled_back", "none"),
        (TransactionEnd::Dropped, "dropped", "none"),
        (failed(TransactionStep::Begin), "failed", "begin"),
        (failed(TransactionStep::Commit), "failed", "commit"),
        (failed(TransactionStep::Rollback), "failed", "rollback"),
    ] {
        for (depth, kind) in [(0, "transaction"), (1, "savepoint"), (70, "savepoint")] {
            let recorded = recorded_during(|| {
                count(&Event::Transaction {
                    dialect: DialectId::Sqlite,
                    depth,
                    end,
                    elapsed: Duration::from_millis(1500),
                });
            });

            assert_eq!(recorded, transaction(kind, outcome, failed_step));
        }
    }
}

#[test]
fn a_guard_counts_its_transaction_once() {
    let recorded = recorded_during(|| {
        let mut outer = TransactionGuard::open(DialectId::Sqlite, 0);

        outer.within(|| drop(TransactionGuard::open(DialectId::Sqlite, 1)));
        outer.committed();
        drop(outer);
        drop(TransactionGuard::none());
    });
    let [dropped, dropped_time] = transaction("savepoint", "dropped", "none");
    let [committed, committed_time] = transaction("transaction", "committed", "none");

    assert_eq!(
        series(&recorded),
        [dropped.0, dropped_time.0, committed.0, committed_time.0]
    );
}
