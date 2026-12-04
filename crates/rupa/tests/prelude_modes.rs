//! `rupa::prelude::*` brings both modes' method traits into scope
//! anonymously. With `sync` and `async` both enabled and nothing else
//! imported, every method call below must resolve to exactly one mode's
//! trait: on executors, on `&E` and `Arc<E>` of them (whose forwarding impls
//! exist in both modes), on transactions and inside generic functions,
//! streaming with `.execute(..)` included.
#![cfg(all(feature = "sync", feature = "async", feature = "memory"))]

use std::fmt::Debug;
use std::future::poll_fn;
use std::pin::Pin;
use std::sync::Arc;

use rupa::asynchronous::Blocking;
use rupa::drivers::memory::{AsyncMemoryDb, MemoryDb};
use rupa::dsl::caps::NativeRls;
use rupa::fetch::Stream;
use rupa::prelude::*;
use rupa::{Dialect, DialectId, SecurityContext, Supports};

#[derive(Debug, Clone, PartialEq, Entity, Insertable)]
#[entity(table = "notes", insert)]
struct Note {
    #[id]
    id: i64,
    title: String,
}

fn add(id: i64) -> Query<u64> {
    insert::<Note>()
        .value(&Note {
            id,
            title: format!("note {id}"),
        })
        .affected()
}

fn sync_db() -> MemoryDb {
    let mut db = MemoryDb::new();

    db.register::<Note>();

    db
}

fn async_db() -> AsyncMemoryDb {
    sync_db().into_async()
}

fn streamed() -> Query<impl Iterator<Item = Note> + Stream<Item = Note>> {
    select::<Note>().order_by(Note::ID.asc()).streamed()
}

fn streamed_ids<E: Debug>(rows: impl Iterator<Item = Result<Note, E>>) -> Vec<i64> {
    rows.map(|note| note.expect("row reads").id).collect()
}

async fn polled_ids<E: Debug>(mut rows: impl Stream<Item = Result<Note, E>> + Unpin) -> Vec<i64> {
    let mut ids = Vec::new();

    while let Some(note) = poll_fn(|cx| Pin::new(&mut rows).poll_next(cx)).await {
        ids.push(note.expect("row reads").id);
    }

    ids
}

fn sync_ids<E: rupa::sync::Executor>(e: &E) -> Vec<i64> {
    select::<Note>()
        .order_by(Note::ID.asc())
        .all()
        .execute(e)
        .expect("select runs")
        .into_iter()
        .map(|note| note.id)
        .collect()
}

fn async_ids<E: rupa::asynchronous::Executor>(e: &E) -> Vec<i64> {
    pollster::block_on(select::<Note>().order_by(Note::ID.asc()).all().execute(e))
        .expect("select runs")
        .into_iter()
        .map(|note| note.id)
        .collect()
}

/// Opens a transaction, inserts `id` in it and in a savepoint, and commits:
/// every call is a method call on a value whose type the caller picks.
fn sync_round_trip<E: rupa::sync::Transactional>(e: &E, id: i64) -> Result<(), E::Error> {
    let outer = add(id);
    let inner = add(id + 1);
    let tx = e.begin()?;

    tx.execute(outer.statement(), outer.expect())?;

    let savepoint = tx.begin()?;

    savepoint.execute(inner.statement(), inner.expect())?;
    savepoint.commit()?;

    tx.commit()
}

/// The async twin of [`sync_round_trip`].
async fn async_round_trip<E: rupa::asynchronous::Transactional>(
    e: &E,
    id: i64,
) -> Result<(), E::Error> {
    let outer = add(id);
    let inner = add(id + 1);
    let tx = e.begin().await?;

    tx.execute(outer.statement(), outer.expect()).await?;

    let savepoint = tx.begin().await?;

    savepoint.execute(inner.statement(), inner.expect()).await?;
    savepoint.commit().await?;

    tx.commit().await
}

#[expect(
    dead_code,
    reason = "compile-only: no enabled dialect has native row-level security"
)]
fn sync_secure<E>(e: &E) -> Result<(), E::Error>
where
    E: rupa::sync::Transactional,
    E::Dialect: Supports<NativeRls>,
{
    let tx = e.begin_with_security(TxOptions::default(), SecurityContext::new())?;

    tx.execute(add(1).statement(), add(1).expect())?;

    tx.commit()
}

#[expect(
    dead_code,
    reason = "compile-only: no enabled dialect has native row-level security"
)]
async fn async_secure<E>(e: &E) -> Result<(), E::Error>
where
    E: rupa::asynchronous::Transactional,
    E::Dialect: Supports<NativeRls>,
{
    let tx = e
        .begin_with_security(TxOptions::default(), SecurityContext::new())
        .await?;

    tx.execute(add(1).statement(), add(1).expect()).await?;

    tx.commit().await
}

#[test]
fn sync_executor_methods_resolve_to_the_sync_traits() {
    let db = sync_db();
    let first = add(1);
    let by_ref = &db;
    let shared = Arc::new(sync_db());

    db.execute(first.statement(), first.expect())
        .expect("execute on the executor");
    assert_eq!(db.dialect().id(), DialectId::Memory);

    let tx = db.begin().expect("begin on the executor");

    tx.execute(add(2).statement(), add(2).expect())
        .expect("execute in the transaction");
    tx.commit().expect("commit");

    let tx = (&by_ref).begin().expect("begin through &E");

    tx.execute(add(3).statement(), add(3).expect())
        .expect("execute through &E's transaction");
    tx.rollback().expect("rollback");
    (&by_ref)
        .execute(add(4).statement(), add(4).expect())
        .expect("execute through &E");

    let tx = shared.begin().expect("begin through Arc<E>");

    tx.commit().expect("commit through Arc<E>'s transaction");
    shared
        .execute(add(1).statement(), add(1).expect())
        .expect("execute through Arc<E>");

    assert_eq!(sync_ids(&db), [1, 2, 4]);
    assert_eq!(sync_ids(&shared), [1]);
}

#[test]
fn async_executor_methods_resolve_to_the_async_traits() {
    let db = async_db();
    let first = add(1);
    let by_ref = &db;
    let shared = Arc::new(async_db());

    pollster::block_on(async {
        db.execute(first.statement(), first.expect())
            .await
            .expect("execute on the executor");
        assert_eq!(db.dialect().id(), DialectId::Memory);

        let tx = db.begin().await.expect("begin on the executor");

        tx.execute(add(2).statement(), add(2).expect())
            .await
            .expect("execute in the transaction");
        tx.commit().await.expect("commit");

        let tx = (&by_ref).begin().await.expect("begin through &E");

        tx.execute(add(3).statement(), add(3).expect())
            .await
            .expect("execute through &E's transaction");
        tx.rollback().await.expect("rollback");
        (&by_ref)
            .execute(add(4).statement(), add(4).expect())
            .await
            .expect("execute through &E");

        let tx = shared.begin().await.expect("begin through Arc<E>");

        tx.commit()
            .await
            .expect("commit through Arc<E>'s transaction");
        shared
            .execute(add(1).statement(), add(1).expect())
            .await
            .expect("execute through Arc<E>");
    });

    assert_eq!(async_ids(&db), [1, 2, 4]);
    assert_eq!(async_ids(&shared), [1]);
}

#[test]
fn rows_resolve_to_each_modes_portal() {
    let sync = sync_db();
    let asynchronous = async_db();

    add(1).execute(&sync).expect("insert on the sync executor");
    pollster::block_on(add(1).execute(&asynchronous)).expect("insert on the async executor");

    let sync_shared = Arc::new(sync.clone());
    let sync_tx = sync.begin().expect("sync begin");

    assert_eq!(
        streamed_ids(streamed().execute(&sync)),
        [1],
        "sync executor"
    );
    assert_eq!(
        streamed_ids(streamed().execute(&(&&sync))),
        [1],
        "&E of a sync executor"
    );
    assert_eq!(
        streamed_ids(streamed().execute(&sync_shared)),
        [1],
        "Arc<E> of a sync executor"
    );
    assert_eq!(
        streamed_ids(streamed().execute(&sync_tx)),
        [1],
        "sync transaction"
    );
    sync_tx.commit().expect("sync commit");

    pollster::block_on(async {
        let async_shared = Arc::new(asynchronous.clone());
        let async_tx = asynchronous.begin().await.expect("async begin");

        assert_eq!(
            polled_ids(streamed().execute(&asynchronous)).await,
            [1],
            "async executor"
        );
        assert_eq!(
            polled_ids(streamed().execute(&(&&asynchronous))).await,
            [1],
            "&E of an async executor"
        );
        assert_eq!(
            polled_ids(streamed().execute(&async_shared)).await,
            [1],
            "Arc<E> of an async executor"
        );
        assert_eq!(
            polled_ids(streamed().execute(&async_tx)).await,
            [1],
            "async transaction"
        );
        async_tx.commit().await.expect("async commit");
    });
}

#[test]
fn a_blocking_executor_resolves_to_the_async_traits() {
    let blocking = Blocking(sync_db());

    pollster::block_on(async {
        let tx = blocking.begin().await.expect("begin on Blocking");

        tx.execute(add(1).statement(), add(1).expect())
            .await
            .expect("execute in Blocking's transaction");
        tx.commit().await.expect("commit");
    });

    assert_eq!(async_ids(&blocking), [1]);
}

#[test]
fn generic_functions_call_their_modes_methods() {
    let sync = sync_db();
    let sync_shared = Arc::new(sync_db());
    let asynchronous = async_db();
    let async_shared = Arc::new(async_db());

    sync_round_trip(&sync, 1).expect("sync executor");
    sync_round_trip(&&sync, 3).expect("&E of a sync executor");
    sync_round_trip(&sync_shared, 1).expect("Arc<E> of a sync executor");
    pollster::block_on(async {
        async_round_trip(&asynchronous, 1)
            .await
            .expect("async executor");
        async_round_trip(&&asynchronous, 3)
            .await
            .expect("&E of an async executor");
        async_round_trip(&async_shared, 1)
            .await
            .expect("Arc<E> of an async executor");
    });

    assert_eq!(sync_ids(&sync), [1, 2, 3, 4]);
    assert_eq!(sync_ids(&sync_shared), [1, 2]);
    assert_eq!(async_ids(&asynchronous), [1, 2, 3, 4]);
    assert_eq!(async_ids(&async_shared), [1, 2]);
}

#[test]
fn security_methods_resolve_and_refuse_a_dialect_without_row_level_security() {
    let sync = sync_db();
    let asynchronous = async_db();

    assert!(
        sync.try_begin_with_security(TxOptions::default(), SecurityContext::new())
            .is_err()
    );
    assert!(
        Arc::new(sync_db())
            .try_begin_with_security(TxOptions::default(), SecurityContext::new())
            .is_err()
    );
    pollster::block_on(async {
        assert!(
            asynchronous
                .try_begin_with_security(TxOptions::default(), SecurityContext::new())
                .await
                .is_err()
        );
        assert!(
            (&&asynchronous)
                .try_begin_with_security(TxOptions::default(), SecurityContext::new())
                .await
                .is_err()
        );
    });
}
