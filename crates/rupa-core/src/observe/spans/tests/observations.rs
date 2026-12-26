//! Observations of single statements and of bare transaction guards.

use std::future;
use std::pin::pin;
use std::task::Poll;
use std::time::Duration;

use tracing::Level;

use super::capture::Capture;
use crate::dialect::DialectId;
use crate::observe::test_support::{Refused, info, poll};
use crate::observe::{Report, Slow, SqlText, StatementInfo, TransactionGuard, awaited, now};
use crate::raw;

const SQL: SqlText<'_> = SqlText::Fixed("SELECT $1");

#[test]
fn a_statement_has_a_span_and_an_event_inside_it() {
    let capture = Capture::new(Level::DEBUG);

    capture
        .during(|| now(info(SQL), Slow::default(), || Ok::<_, Refused>(())))
        .expect("the statement succeeds");

    let log = capture.log();
    let (span, event) = (&log.spans[0], &log.events[0]);

    assert_eq!((log.spans.len(), log.events.len()), (1, 1));
    assert_eq!(
        (span.name, span.target.as_str(), span.level, span.parent),
        ("statement", "rupa::statement", Level::DEBUG, None)
    );
    assert_eq!(
        (event.target.as_str(), event.level, event.parent),
        ("rupa::statement", Level::DEBUG, Some(0))
    );

    for seen in [span, event] {
        assert_eq!(seen.field("db.system.name"), Some("postgresql"));
        assert_eq!(seen.field("db.operation.name"), Some("raw"));
        assert_eq!(seen.field("db.query.text"), Some("SELECT $1"));
        assert_eq!(seen.field("outcome"), Some("succeeded"));
        assert_eq!(seen.field("error.type"), None);
    }

    assert!(event.field("elapsed_seconds").is_some());
    assert_eq!(event.field("slow"), Some("false"));
}

#[test]
fn a_statement_reported_without_text_shows_everything_else() {
    let capture = Capture::new(Level::TRACE);

    capture.during(|| {
        for report in [Report::WithoutText, Report::Observed] {
            let sync = report.now(info(SQL), Slow::default(), || Ok::<_, Refused>(1));
            let asynchronous =
                poll(pin!(report.awaited(info(SQL), Slow::default(), async {
                    Err::<(), _>(Refused)
                })));

            assert!(matches!(sync, Ok(1)));
            assert!(matches!(asynchronous, Poll::Ready(Err(Refused))));
        }
    });

    let log = capture.log();

    for seen in [&log.spans, &log.events] {
        let texts: Vec<_> = seen
            .iter()
            .map(|seen| (seen.field("outcome"), seen.field("db.query.text")))
            .collect();

        assert_eq!(
            texts,
            [
                (Some("succeeded"), None),
                (Some("failed"), None),
                (Some("succeeded"), Some("SELECT $1")),
                (Some("failed"), Some("SELECT $1")),
            ]
        );
    }
}

#[test]
fn a_statement_reported_without_text_is_never_slow() {
    let capture = Capture::new(Level::TRACE);
    let always = Slow::from(Some(Duration::ZERO));

    capture.during(|| {
        for report in [Report::WithoutText, Report::Observed] {
            let sync = report.now(info(SQL), always, || Ok::<_, Refused>(()));
            let asynchronous = poll(pin!(
                report.awaited(info(SQL), always, async { Ok::<_, Refused>(()) })
            ));

            assert!(sync.is_ok());
            assert!(matches!(asynchronous, Poll::Ready(Ok(()))));
        }
    });

    let log = capture.log();
    let slow: Vec<_> = log
        .events
        .iter()
        .map(|event| (event.level, event.field("slow")))
        .collect();

    assert_eq!(
        slow,
        [
            (Level::DEBUG, Some("false")),
            (Level::DEBUG, Some("false")),
            (Level::WARN, Some("true")),
            (Level::WARN, Some("true")),
        ]
    );
}

#[test]
fn a_failure_is_a_warning_with_its_kind() {
    let capture = Capture::new(Level::DEBUG);

    let failed = capture.during(|| now(info(SQL), Slow::default(), || Err::<(), _>(Refused)));

    let log = capture.log();

    assert!(failed.is_err());
    assert_eq!(log.events[0].level, Level::WARN);

    for seen in [&log.spans[0], &log.events[0]] {
        assert_eq!(seen.field("outcome"), Some("failed"));
        assert_eq!(seen.field("error.type"), Some("Constraint(Unique)"));
    }
}

#[test]
fn a_slow_statement_keeps_its_fields_when_only_warnings_are_taken() {
    let capture = Capture::new(Level::WARN);

    capture
        .during(|| {
            now(info(SQL), Some(Duration::ZERO).into(), || {
                Ok::<_, Refused>(())
            })
        })
        .expect("the statement succeeds");

    let log = capture.log();
    let event = &log.events[0];

    assert!(log.spans.is_empty());
    assert_eq!(
        (event.level, event.field("slow")),
        (Level::WARN, Some("true"))
    );
    assert_eq!(event.field("db.system.name"), Some("postgresql"));
    assert_eq!(event.field("db.operation.name"), Some("raw"));
    assert_eq!(event.field("db.query.text"), Some("SELECT $1"));
}

#[test]
fn statements_and_savepoints_are_children_of_their_transaction() {
    let capture = Capture::new(Level::DEBUG);

    capture.during(|| {
        let mut transaction = TransactionGuard::open(DialectId::Sqlite, 0);

        transaction.within(|| {
            now(info(SQL), Slow::default(), || Ok::<_, Refused>(())).expect("it succeeds");

            TransactionGuard::open(DialectId::Sqlite, 1).rolled_back();
        });

        transaction.committed();
        drop(TransactionGuard::open(DialectId::Sqlite, 0));
    });

    let log = capture.log();
    let spans: Vec<_> = log
        .spans
        .iter()
        .map(|span| (span.name, span.parent, span.field("outcome")))
        .collect();
    let events: Vec<_> = log
        .events
        .iter()
        .map(|event| (event.target.as_str(), event.parent, event.field("outcome")))
        .collect();

    assert_eq!(
        spans,
        [
            ("transaction", None, Some("committed")),
            ("statement", Some(0), Some("succeeded")),
            ("transaction", Some(0), Some("rolled_back")),
            ("transaction", None, Some("dropped")),
        ]
    );
    assert_eq!(
        events,
        [
            ("rupa::statement", Some(1), Some("succeeded")),
            ("rupa::transaction", Some(2), Some("rolled_back")),
            ("rupa::transaction", Some(0), Some("committed")),
            ("rupa::transaction", Some(3), Some("dropped")),
        ]
    );
    assert_eq!(log.spans[2].field("depth"), Some("1"));
    assert_eq!(log.events[1].level, Level::DEBUG);
    assert_eq!(log.events[1].field("db.system.name"), Some("sqlite"));
    assert!(log.events[1].field("elapsed_seconds").is_some());
    assert!(log.entered.is_empty());
}

#[test]
fn a_cancelled_statement_is_reported_inside_its_transaction() {
    let capture = Capture::new(Level::DEBUG);

    capture.during(|| {
        let transaction = TransactionGuard::open(DialectId::Postgres, 0);
        let mut call = pin!(transaction.awaited(awaited(
            info(SQL),
            Slow::default(),
            future::pending::<Result<(), Refused>>(),
        )));

        assert!(poll(call.as_mut()).is_pending());
        assert!(capture.log().entered.is_empty());
    });

    let log = capture.log();

    assert_eq!(log.spans[1].parent, Some(0));
    assert_eq!(log.spans[1].field("outcome"), Some("cancelled"));
    assert_eq!(
        (log.events[0].level, log.events[0].parent),
        (Level::DEBUG, Some(1))
    );
    assert_eq!(log.events[0].field("outcome"), Some("cancelled"));
    assert_eq!(log.spans[0].field("outcome"), Some("dropped"));
}

#[test]
fn values_run_time_sql_and_error_messages_never_appear() {
    let capture = Capture::new(Level::TRACE);
    let query = raw()
        .sql("SELECT made_at_run_time")
        .bind(String::from("bound-secret"))
        .rows::<i64>();
    let info = StatementInfo::new(DialectId::Postgres, query.statement(), SqlText::Runtime);

    let failed = capture.during(|| now(info, Slow::default(), || Err::<(), _>(Refused)));

    let log = capture.log();
    let everything = format!("{log:?}");

    assert!(failed.is_err());
    assert_eq!((log.spans.len(), log.events.len()), (1, 1));
    assert_eq!(log.spans[0].field("db.query.text"), None);
    assert_eq!(log.events[0].field("db.query.text"), None);

    for secret in ["bound-secret", "made_at_run_time", "ada@example.org"] {
        assert!(!everything.contains(secret), "{secret} appears");
    }
}
