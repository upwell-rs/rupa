//! Transactions: how each end is reported, and what runs inside them.

use std::pin::pin;
use std::task::Poll;

use super::recorder::{Recorder, Written};
use crate::dialect::DialectId;
use crate::exec::ExecError as _;
use crate::observe::event::{Level, TransactionEnd};
use crate::observe::test_support::{Refused, info, poll};
use crate::observe::transaction::Observation;
use crate::observe::work::run_now;
use crate::observe::{Slow, SqlText, TransactionStep, Work};

fn open(depth: u32) -> Observation<Recorder> {
    Observation::open(DialectId::Sqlite, depth)
}

fn written(text: &str, spans: &[&str]) -> Written {
    Written {
        level: Level::Debug,
        target: "rupa::transaction",
        text: text.to_owned(),
        spans: spans.iter().map(|&span| span.to_owned()).collect(),
    }
}

#[test]
fn each_end_is_reported_once() {
    for end in [TransactionEnd::Committed, TransactionEnd::RolledBack] {
        let mut transaction = open(0);

        transaction.finish(end);
        drop(transaction);
    }

    drop(open(0));

    assert_eq!(
        Recorder::written(),
        [
            written("transaction on sqlite committed after <time>", &["tx 0"]),
            written("transaction on sqlite rolled_back after <time>", &["tx 0"]),
            written("transaction on sqlite dropped after <time>", &["tx 0"]),
        ]
    );
}

#[test]
fn a_failed_step_is_a_warning_with_its_kind_and_not_reported_as_dropped() {
    for step in [
        TransactionStep::Begin,
        TransactionStep::Commit,
        TransactionStep::Rollback,
    ] {
        open(0).finish(TransactionEnd::Failed {
            step,
            kind: Refused.kind(),
        });
    }

    let texts: Vec<_> = Recorder::written()
        .into_iter()
        .map(|event| (event.level, event.text))
        .collect();
    let failed = |step| {
        let text =
            format!("transaction on sqlite failed to {step} after <time> (Constraint(Unique))");

        (Level::Warn, text)
    };

    assert_eq!(
        texts,
        [failed("begin"), failed("commit"), failed("rollback")]
    );
}

#[test]
fn statements_and_savepoints_run_inside_the_transactions_span() {
    let transaction = open(0);

    transaction.within(|| {
        let work = Work::Statement {
            info: info(SqlText::Runtime),
            slow: Slow::default(),
        };

        run_now::<Recorder, _, Refused>(work, || Ok(())).expect("the statement succeeds");

        drop(open(1));
    });

    let events = Recorder::written();

    assert_eq!(events.len(), 2);
    assert_eq!(events[0].spans, ["tx 0", "raw"]);
    assert_eq!(
        events[1],
        written(
            "savepoint 1 on sqlite dropped after <time>",
            &["tx 0", "tx 1"]
        )
    );
}

#[test]
fn an_awaited_call_is_polled_inside_the_transactions_span() {
    let transaction = open(0);
    let entered = poll(pin!(transaction.awaited(async { Recorder::entered() })));

    assert_eq!(entered, Poll::Ready(vec!["tx 0".to_owned()]));
    assert!(Recorder::entered().is_empty());
}
