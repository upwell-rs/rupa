//! The active signals, with no subscriber: results pass through. Without a
//! feature that listens, observations are free too.

use std::future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use super::recorder::{Refused, info};
use crate::dialect::DialectId;
use crate::observe::{Slow, SqlText, TransactionGuard, awaited, now};

const SLOW: Option<Duration> = Some(Duration::ZERO);

#[test]
fn results_pass_through() {
    let mut cx = Context::from_waker(Waker::noop());
    let info = info(SqlText::Fixed("SELECT 1"));

    let done = now(info, SLOW.into(), || Ok::<_, Refused>(1));
    let refused = now(info, SLOW.into(), || Err::<(), _>(Refused));
    let ready = pin!(awaited(info, SLOW.into(), async { Ok::<_, Refused>(2) })).poll(&mut cx);
    let mut guard = TransactionGuard::open(DialectId::Postgres, 0);
    let inside = guard.within(|| 3);
    let inside_too = pin!(guard.awaited(async { 4 })).poll(&mut cx);

    guard.committed();
    drop(TransactionGuard::open(DialectId::Postgres, 0));

    {
        let mut cancelled = pin!(awaited(
            info,
            SLOW.into(),
            future::pending::<Result<(), Refused>>()
        ));

        assert!(cancelled.as_mut().poll(&mut cx).is_pending());
    }

    assert!(matches!(done, Ok(1)));
    assert!(refused.is_err());
    assert!(matches!(ready, Poll::Ready(Ok(2))));
    assert_eq!(inside, 3);
    assert_eq!(inside_too, Poll::Ready(4));

    #[cfg(not(feature = "tracing"))]
    assert_eq!(crate::observe::clock::READS.get(), 0);
}

#[cfg(not(feature = "tracing"))]
#[test]
fn an_observation_takes_no_space() {
    let run = future::ready(Ok::<_, Refused>(1_u64));
    let size = size_of_val(&run);

    let observed = awaited(info(SqlText::Runtime), Slow::default(), run);

    assert_eq!(size_of_val(&observed), size);
    assert_eq!(size_of::<TransactionGuard>(), 0);
}

#[test]
fn observations_can_move_between_threads() {
    fn sendable(_: &(impl Send + Sync)) {}

    sendable(&TransactionGuard::open(DialectId::Postgres, 0));
    sendable(&awaited(
        info(SqlText::Runtime),
        Slow::default(),
        future::ready(Ok::<_, Refused>(())),
    ));
}
