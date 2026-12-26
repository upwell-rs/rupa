//! The active signals, with no subscriber or logger: results pass through.
//! Without a feature that listens, observations are free too.

use std::future;
use std::pin::pin;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use crate::dialect::DialectId;
use crate::ir::TableRef;
use crate::observe::test_support::{Refused, info, poll};
use crate::observe::{
    Fetches, MigrationCommand, MigrationDirection, MigrationInfo, MigrationRun, MigrationVersion,
    SchemaChange, Slow, SqlText, TransactionGuard, Work, awaited, now,
};
use crate::schema::SchemaOp;

const SLOW: Option<Duration> = Some(Duration::ZERO);

#[test]
fn results_pass_through() {
    let info = info(SqlText::Fixed("SELECT 1"));

    let done = now(info, SLOW.into(), || Ok::<_, Refused>(1));
    let refused = now(info, SLOW.into(), || Err::<(), _>(Refused));
    let ready = poll(pin!(awaited(info, SLOW.into(), async {
        Ok::<_, Refused>(2)
    })));
    let mut guard = TransactionGuard::open(DialectId::Postgres, 0);
    let inside = guard.within(|| 3);
    let inside_too = poll(pin!(guard.awaited(async { 4 })));

    guard.committed();
    drop(TransactionGuard::open(DialectId::Postgres, 0));

    {
        let mut cancelled = pin!(awaited(
            info,
            SLOW.into(),
            future::pending::<Result<(), Refused>>()
        ));

        assert!(poll(cancelled.as_mut()).is_pending());
    }

    assert!(matches!(done, Ok(1)));
    assert!(refused.is_err());
    assert!(matches!(ready, Poll::Ready(Ok(2))));
    assert_eq!(inside, 3);
    assert_eq!(inside_too, Poll::Ready(4));

    #[cfg(not(any(feature = "tracing", feature = "log", feature = "metrics")))]
    assert_eq!(crate::observe::clock::READS.get(), 0);
}

#[cfg(not(any(feature = "tracing", feature = "log", feature = "metrics")))]
#[test]
fn an_observation_takes_no_space() {
    let run = future::ready(Ok::<_, Refused>(1_u64));
    let size = size_of_val(&run);

    let observed = awaited(info(SqlText::Runtime), Slow::default(), run);

    assert_eq!(size_of_val(&observed), size);
    assert_eq!(size_of::<TransactionGuard>(), 0);
    assert_eq!(size_of::<Fetches>(), 0);
}

#[test]
fn every_kind_of_work_passes_its_result_through() {
    let run = MigrationRun::new(DialectId::MySql, None, MigrationCommand::ReadSchema);
    let version = MigrationVersion::new(1, 4);
    let migration = MigrationInfo::new(DialectId::MySql, "app", version, MigrationDirection::Apply);
    let change = SchemaChange::of(DialectId::MySql, &SchemaOp::DropTable(TableRef::new("t")));

    for work in [
        Work::Connection(DialectId::MySql),
        Work::Checkout(DialectId::MySql),
        Work::MigrationRun(run),
        Work::Migration(migration),
        Work::SchemaChange(change),
    ] {
        let run = future::ready(Err::<(), _>(Refused));
        let size = size_of_val(&run);
        let mut observed = pin!(work.awaited(run));

        #[cfg(not(any(feature = "tracing", feature = "log", feature = "metrics")))]
        assert_eq!(size_of_val(&*observed), size);
        #[cfg(any(feature = "tracing", feature = "log", feature = "metrics"))]
        assert!(size_of_val(&*observed) > size);

        assert!(matches!(work.now(|| Ok::<_, Refused>(1)), Ok(1)));
        assert!(matches!(poll(observed.as_mut()), Poll::Ready(Err(Refused))));
    }

    let text = Arc::from("SELECT 1");
    let mut fetches = Fetches::of(info(SqlText::Fixed(&text)), &text);

    fetches.failed(&Refused);

    #[cfg(not(any(feature = "tracing", feature = "log", feature = "metrics")))]
    {
        assert_eq!(Arc::strong_count(&text), 1);
        assert_eq!(crate::observe::clock::READS.get(), 0);
    }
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
