//! Streamed results through the forwarders: references and smart pointers,
//! a secured transaction and a pooled connection all stream as the
//! database does; the shared cases are in `rupa_conformance::rows`.

use std::future::poll_fn;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;

use rupa::asynchronous::{Blocking, Pool as _, SingleConnection};
use rupa::core::__macro_support::complete_write_dyn_awaited;
use rupa::fetch::Stream;
use rupa::prelude::*;
use rupa::sync::Portal;
use rupa::{SecureTx, SecurityContext};
use rupa_conformance::{NewNote, Note};
use rupa_driver_memory::{AsyncMemoryDb, MemoryDb};

fn db(notes: usize) -> MemoryDb {
    let mut db = MemoryDb::new();

    db.register::<Note>();

    for n in 1..=notes {
        insert::<Note>()
            .values(&NewNote {
                title: format!("n{n}"),
                pinned: false,
            })
            .affected()
            .execute(&db)
            .expect("insert");
    }

    db
}

fn every_note() -> Query<impl Iterator<Item = Note> + Stream<Item = Note>> {
    select::<Note>().order_by(Note::ID.asc()).streamed()
}

fn count<P: Portal>(portal: &P) -> usize {
    every_note()
        .execute(&portal)
        .collect::<Result<Vec<_>, _>>()
        .expect("every row reads")
        .len()
}

#[test]
fn references_and_smart_pointers_stream() {
    let shared = Arc::new(db(2));

    assert_eq!(count(&&*shared), 2);
    assert_eq!(count(&shared), 2);
    assert_eq!(count(&Rc::new(db(2))), 2);
    assert_eq!(count(&Box::new(db(2))), 2);
}

#[test]
fn a_secured_transaction_streams_on_its_transaction() {
    let db = db(3);
    let tx = SecureTx::from_parts(db.begin().expect("begin"), SecurityContext::new());

    assert_eq!(count(&tx), 3);
}

#[test]
fn the_busy_database_refuses_through_every_handle() {
    let db = db(2);
    let mut open = every_note().execute(&db);

    open.next().expect("a first row").expect("it reads");

    let error = select::<Note>()
        .all()
        .execute(&Arc::new(&db))
        .expect_err("busy through a forwarder");

    assert_eq!(error.to_string(), rupa::TxError::Busy.to_string());

    drop(open);

    assert_eq!(count(&db), 2, "free again once the result is dropped");
}

#[test]
fn a_checked_out_connection_streams() {
    let pool = SingleConnection::new(AsyncMemoryDb::from(db(3)));

    pollster::block_on(async {
        let conn = pool.get().await.expect("checkout");
        let mut notes = every_note().execute(&conn);
        let mut titles = Vec::new();

        while let Some(note) = poll_fn(|cx| Pin::new(&mut notes).poll_next(cx)).await {
            titles.push(note.expect("every row reads").title);
        }

        assert_eq!(titles, ["n1", "n2", "n3"]);
    });
}

#[test]
fn a_streamed_insert_returns_its_rows() {
    let db = db(0);
    let inserted = insert::<Note>()
        .values(&[
            NewNote {
                title: "a".into(),
                pinned: false,
            },
            NewNote {
                title: "b".into(),
                pinned: true,
            },
        ])
        .returning::<Vec<Note>>()
        .batches(std::num::NonZeroUsize::MIN);
    let batches: Vec<Vec<Note>> = inserted
        .execute(&db)
        .collect::<Result<_, _>>()
        .expect("both rows insert");

    assert_eq!(batches.len(), 2);
    assert_eq!(count(&db), 2);
}

#[test]
fn an_erased_transaction_streams_through_the_one_it_wraps() {
    let erased = rupa::sync::BoxExecutor::new(db(3));
    let tx = erased.begin().expect("begin");

    assert_eq!(count(&tx), 3);

    {
        let mut open = every_note().execute(&tx);

        open.next().expect("a first row").expect("it reads");

        let error = select::<Note>()
            .all()
            .execute(&tx)
            .expect_err("busy while a result is open");

        assert!(format!("{error:?}").contains("Busy"), "{error:?}");
    }

    tx.commit().expect("commit once the result is gone");
}

#[test]
fn an_erased_async_transaction_streams_unless_it_wraps_a_blocking_one() {
    pollster::block_on(async {
        let erased = rupa::asynchronous::BoxExecutor::new(AsyncMemoryDb::from(db(2)));
        let tx = erased.begin().await.expect("begin");
        let mut notes = every_note().execute(&tx);
        let mut titles = Vec::new();

        while let Some(note) = poll_fn(|cx| Pin::new(&mut notes).poll_next(cx)).await {
            titles.push(note.expect("every row reads").title);
        }

        assert_eq!(titles, ["n1", "n2"]);

        let blocking = rupa::asynchronous::BoxExecutor::new(Blocking(db(2)));
        let tx = blocking.begin().await.expect("begin");
        let mut refused = every_note().execute(&tx);
        let first = poll_fn(|cx| Pin::new(&mut refused).poll_next(cx))
            .await
            .expect("the failure is the one item");

        assert!(
            format!("{:?}", first.expect_err("refused")).contains("CannotStream"),
            "a blocking transaction doesn't stream"
        );
        assert!(
            poll_fn(|cx| Pin::new(&mut refused).poll_next(cx))
                .await
                .is_none()
        );
    });
}

#[test]
fn every_executor_that_streams_lends_its_portal() {
    let sync = rupa::sync::BoxExecutor::new(db(1));
    let tx = sync.begin().expect("begin");
    let memory = db(1);
    let shared = Arc::new(db(1));
    let blocking = Blocking(db(1));
    let awaited = AsyncMemoryDb::from(db(1));
    let single = SingleConnection::new(AsyncMemoryDb::from(db(1)));
    let single_blocking = SingleConnection::new(Blocking(db(1)));

    assert!(memory.sync_portal().is_some(), "the database is a portal");
    assert!(shared.sync_portal().is_some(), "smart pointers forward it");
    assert!(tx.sync_portal().is_some(), "a BoxTx lends the one it wraps");
    assert!(sync.sync_portal().is_some(), "and so does a BoxExecutor");
    assert!(memory.async_portal().is_none(), "a sync cursor isn't Send");
    assert!(awaited.async_portal().is_some());
    assert!(blocking.async_portal().is_none(), "Blocking doesn't stream");
    assert!(blocking.sync_portal().is_none());
    assert!(
        single.async_portal().is_some(),
        "a SingleConnection lends its connection's portal"
    );
    assert!(
        single_blocking.async_portal().is_none(),
        "but not one its connection doesn't have"
    );
}

/// What a `SingleConnection` lends is a connection too: a write runs on it in
/// one checkout.
#[test]
fn a_lent_portal_runs_a_write() {
    let single = SingleConnection::new(AsyncMemoryDb::from(db(1)));
    let lent = single.async_portal().expect("the memory database streams");
    let new = NewNote {
        title: "n2".into(),
        pinned: true,
    };

    let id = pollster::block_on(complete_write_dyn_awaited(
        lent,
        insert::<Note>().values(&new).returning_id(),
    ));

    assert_eq!(id.expect("inserts"), 2);

    let note = pollster::block_on(get::<Note>(&2).execute(&single)).expect("reads");

    assert_eq!(note.map(|note| note.title), Some(new.title));
}
