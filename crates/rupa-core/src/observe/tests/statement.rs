//! Statements: how each end is reported, and when.

use std::future;
use std::panic::resume_unwind;
use std::pin::pin;
use std::sync::mpsc::{self, Sender};
use std::task::Poll;
use std::thread;
use std::time::Duration;

use super::recorder::{Recorder, Written};
use crate::config::PoolConfig;
use crate::ir::Statement;
use crate::observe::clock::READS;
use crate::observe::event::{End, Event, Level};
use crate::observe::test_support::{Refused, info, poll};
use crate::observe::work::{Observed, run_now};
use crate::observe::{Operation, Slow, SqlText, Work};
use crate::security::SecurityContext;

const SQL: SqlText<'_> = SqlText::Fixed("SELECT $1");

fn written(level: Level, text: &str) -> Written {
    Written {
        level,
        target: "rupa::statement",
        text: text.to_owned(),
        spans: vec!["raw".to_owned()],
    }
}

fn observed<F>(run: F) -> Observed<'static, F, Recorder> {
    Observed::new(raw_statement(SQL), run)
}

/// The work of sending a raw statement as `sql`.
fn raw_statement(sql: SqlText<'_>) -> Work<'_> {
    let slow = Slow::default();

    Work::Statement {
        info: info(sql),
        slow,
    }
}

#[test]
fn a_sync_statement_is_reported_once_inside_its_span() {
    let entered = run_now::<Recorder, _, Refused>(raw_statement(SQL), || Ok(Recorder::entered()));

    assert_eq!(entered.expect("the statement succeeds"), ["raw"]);
    assert_eq!(
        Recorder::written(),
        [written(
            Level::Debug,
            "raw on postgresql took <time>: SELECT $1"
        )]
    );
    assert_eq!(Recorder::ended(), ["raw"]);
    assert_eq!(READS.get(), 2);
}

#[test]
fn a_failure_is_a_warning_with_its_kind_only() {
    let sync = run_now::<Recorder, (), _>(raw_statement(SQL), || Err(Refused));
    let asynchronous = poll(pin!(observed(async { Err::<(), _>(Refused) })));

    let warning = written(
        Level::Warn,
        "raw on postgresql failed after <time> (Constraint(Unique)): SELECT $1",
    );

    assert!(sync.is_err());
    assert!(matches!(asynchronous, Poll::Ready(Err(Refused))));
    assert_eq!(Recorder::written(), [warning.clone(), warning]);
}

#[test]
fn a_statement_that_reaches_the_threshold_is_a_warning() {
    for threshold in [Duration::MAX, Duration::ZERO] {
        let work = Work::Statement {
            info: info(SQL),
            slow: Some(threshold).into(),
        };

        run_now::<Recorder, _, Refused>(work, || Ok(())).expect("the statement succeeds");
    }

    assert_eq!(
        Recorder::written(),
        [
            written(Level::Debug, "raw on postgresql took <time>: SELECT $1"),
            written(Level::Warn, "slow raw on postgresql took <time>: SELECT $1"),
        ]
    );
}

#[test]
fn a_pool_config_replaces_the_managers_threshold_only_when_it_sets_one() {
    let own = Slow::from(Some(Duration::from_secs(1)));
    let threshold = Some(Duration::from_secs(2));
    let set = PoolConfig::default().slow_statement(threshold);

    assert_eq!(own.in_pool(&PoolConfig::default()), own);
    assert_eq!(own.in_pool(&set), Slow::from(threshold));
}

#[test]
fn text_made_at_run_time_is_left_out() {
    run_now::<Recorder, _, Refused>(raw_statement(SqlText::Runtime), || Ok(()))
        .expect("the statement succeeds");

    assert_eq!(
        Recorder::written(),
        [written(Level::Debug, "raw on postgresql took <time>")]
    );
}

#[test]
fn an_awaited_statement_enters_its_span_for_each_poll_only() {
    let mut polls = 0;
    let mut future = pin!(observed(future::poll_fn(|_| {
        assert_eq!(Recorder::entered(), ["raw"]);
        polls += 1;

        match polls {
            1 => Poll::Pending,
            _ => Poll::Ready(Ok::<_, Refused>(())),
        }
    })));

    assert!(poll(future.as_mut()).is_pending());
    assert!(Recorder::entered().is_empty());
    assert!(Recorder::written().is_empty());

    assert!(poll(future.as_mut()).is_ready());
    assert!(Recorder::entered().is_empty());
    assert_eq!(
        Recorder::written(),
        [written(
            Level::Debug,
            "raw on postgresql took <time>: SELECT $1"
        )]
    );
}

#[test]
fn a_statement_dropped_in_flight_is_cancelled() {
    {
        let mut future = pin!(observed(future::pending::<Result<(), Refused>>()));

        assert!(poll(future.as_mut()).is_pending());
    }

    assert_eq!(
        Recorder::written(),
        [written(
            Level::Debug,
            "raw on postgresql cancelled after <time>: SELECT $1"
        )]
    );
}

#[test]
fn a_statement_never_polled_is_not_reported() {
    drop(observed(future::pending::<Result<(), Refused>>()));

    assert!(Recorder::written().is_empty());
    assert_eq!(READS.get(), 0);
}

/// Sends what its thread recorded when it is dropped, also by a panic.
struct SendOnExit(Sender<Vec<Written>>);

impl Drop for SendOnExit {
    fn drop(&mut self) {
        self.0
            .send(Recorder::written())
            .expect("the test waits for the thread");
    }
}

#[test]
fn a_panic_is_a_cancelled_statement() {
    let (sender, recorded) = mpsc::channel();
    let panicked = thread::spawn(|| {
        let _exit = SendOnExit(sender);

        run_now::<Recorder, (), Refused>(raw_statement(SQL), || {
            resume_unwind(Box::new("the driver panicked"))
        })
    })
    .join();

    assert!(panicked.is_err());
    assert_eq!(
        recorded.recv().expect("the thread sent its events"),
        [written(
            Level::Debug,
            "raw on postgresql cancelled after <time>: SELECT $1"
        )]
    );
}

#[test]
fn applying_a_security_context_is_not_a_select() {
    let statement = Statement::ApplySecurity(SecurityContext::default());

    assert_eq!(Operation::of(&statement), Operation::Security);
    assert_eq!(Operation::Security.as_str(), "security");
}

#[test]
fn a_cancelled_slow_statement_is_a_warning() {
    let event = Event::Statement {
        info: info(SQL),
        end: End::Cancelled,
        elapsed: Duration::from_secs(1),
        slow: true,
    };

    assert_eq!(event.level(), Some(Level::Warn));
    assert_eq!(
        event.to_string(),
        "slow raw on postgresql cancelled after 1s: SELECT $1"
    );
}
