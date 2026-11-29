//! Transaction-control statements cancelled in flight: a `begin`, savepoint
//! or `commit` whose future is dropped after its first poll leaves the
//! session's transaction state unknown, so the connection is poisoned and
//! a pool discards it.
//!
//! For natively async drivers only: their first poll sends the statement
//! and then waits for the server's answer. A sync driver behind `Blocking`,
//! or the in-memory database, answers in that poll, so nothing is ever in
//! flight.

use std::fmt::Debug;
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Waker};

use rupa::prelude::*;
use rupa::{AsyncExecutor, AsyncPool, AsyncTransaction, AsyncTransactional, AsyncTxConnection};

use crate::fixture::{NewNote, Note};

/// Polls `future` once and drops it; panics unless it was still waiting
/// for the server, as `what`.
fn cancel_in_flight<F: Future>(future: F, what: &str) {
    let mut cx = Context::from_waker(Waker::noop());

    assert!(
        pin!(future).poll(&mut cx).is_pending(),
        "{what}: sent, and waiting for the answer"
    );
}

/// Asserts that `conn` is poisoned: dirty, discarded by a pool, and
/// refusing `clean` and new transactions with `TxError::Poisoned`.
async fn assert_poisoned<E>(conn: &E, what: &str)
where
    E: AsyncTransactional + AsyncTxConnection,
    E::Error: Debug,
{
    assert!(conn.is_dirty(), "{what}: not reusable as it is");
    assert!(conn.owes_lock_release(), "{what}: a pool discards it");

    let clean = format!("{:?}", conn.clean().await.expect_err("poisoned"));

    assert!(clean.contains("Poisoned"), "{what}: {clean}");

    let begin = match conn.begin().await {
        Ok(_) => panic!("{what}: a poisoned connection opened a transaction"),
        Err(e) => format!("{e:?}"),
    };

    assert!(begin.contains("Poisoned"), "{what}: {begin}");
}

async fn add<E: AsyncExecutor>(e: &E, title: &str) {
    insert::<Note>()
        .value(&NewNote {
            title: title.into(),
            pinned: false,
        })
        .affected()
        .execute(e)
        .await
        .expect("insert");
}

async fn has<E: AsyncExecutor>(e: &E, title: &str) -> bool {
    select::<Note>()
        .filter(Note::TITLE.eq(title))
        .exists()
        .execute(e)
        .await
        .expect("select")
}

/// A `BEGIN`, a `SAVEPOINT` and a `COMMIT`, each cancelled in flight on a
/// fresh connection from `connect`, poison it. A cancelled `COMMIT` is not
/// retried: whether it took effect is unknown. Needs the conformance
/// schema.
pub async fn cancelled_tx_control<E, F>(mut connect: F)
where
    F: AsyncFnMut() -> E,
    E: AsyncTransactional + AsyncTxConnection,
    E::Error: Debug,
{
    let victim = connect().await;

    cancel_in_flight(victim.begin(), "BEGIN");
    assert_poisoned(&victim, "BEGIN").await;

    let victim = connect().await;
    let tx = victim.begin().await.expect("begun");

    cancel_in_flight(tx.begin(), "SAVEPOINT");
    drop(tx);
    assert_poisoned(&victim, "SAVEPOINT").await;

    let victim = connect().await;
    let tx = victim.begin().await.expect("begun");

    add(&tx, "cancelled-commit").await;
    cancel_in_flight(tx.commit(), "COMMIT");
    assert_poisoned(&victim, "COMMIT").await;
}

/// A `BEGIN` cancelled in flight on a connection of `pool` closes that
/// connection rather than returning it, so the next `begin` and write on
/// the pool behave as if no transaction was open. `pool` must have no
/// other connections in use, and the conformance schema.
pub async fn cancelled_pooled_begin<P>(pool: &P)
where
    P: AsyncPool,
    P::Error: Debug,
{
    {
        let conn = pool.get().await.expect("checked out");

        cancel_in_flight(conn.begin(), "pooled BEGIN");

        assert!(conn.owes_lock_release(), "poisoned");
    }

    assert_eq!(pool.status().size, 0, "closed, not returned to the pool");

    let tx = pool.begin().await.expect("a fresh transaction");

    add(&tx, "after-cancel-kept").await;
    tx.commit().await.expect("committed");

    let tx = pool.begin().await.expect("a fresh transaction");

    add(&tx, "after-cancel-gone").await;
    tx.rollback().await.expect("rolled back");

    assert!(
        has(pool, "after-cancel-kept").await,
        "the commit took effect"
    );
    assert!(
        !has(pool, "after-cancel-gone").await,
        "the rollback undid the write: it ran in its own transaction"
    );
}
