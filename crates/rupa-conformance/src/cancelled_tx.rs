//! Transaction-control statements cancelled in flight: a `begin`, savepoint
//! or `commit` whose future is dropped after its first poll leaves the
//! session's transaction state unknown, so the connection is poisoned and
//! a pool discards it.
//!
//! For natively async drivers. Whether the first poll is still waiting is
//! up to the driver and the server: sqlx can read a fast local server's
//! answer within that poll. A first poll that completes is legal, and its
//! outcome is known, so the case then checks the opposite: the connection
//! is not poisoned and holds what completed. Each scenario retries on a
//! fresh connection until one attempt is pending, up to [`ATTEMPTS`], and
//! only reports (never fails) when none was: `rupa-core`'s tests carry the
//! mechanism deterministically.

use std::fmt::Debug;
use std::future::{Future, pending, poll_fn};
use std::pin::pin;
use std::sync::atomic::{AtomicU32, Ordering};
use std::task::{Context, Poll, Waker};

use rupa::prelude::*;
use rupa::{AsyncExecutor, AsyncPool, AsyncTransaction, AsyncTransactional, AsyncTxConnection};

use crate::deadline::{Deadline, LOCK_DEADLINE};
use crate::fixture::{NewNote, Note, SetPinned};

/// How many fresh connections a scenario tries before it gives up on
/// catching a statement in flight.
pub const ATTEMPTS: u32 = 20;

/// Polls `future` once and drops it if it is still pending.
fn poll_once<F: Future>(future: F) -> Poll<F::Output> {
    let mut cx = Context::from_waker(Waker::noop());

    pin!(future).poll(&mut cx)
}

/// Runs `attempt` until it reports a statement cancelled in flight (`true`),
/// at most [`ATTEMPTS`] times; reports when none was.
async fn until_in_flight(what: &str, mut attempt: impl AsyncFnMut(u32) -> bool) {
    for n in 0..ATTEMPTS {
        if attempt(n).await {
            return;
        }
    }

    eprintln!(
        "conformance {what}: answered within the first poll in all {ATTEMPTS} attempts; \
         the cancellation itself is covered by rupa-core's tests"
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

/// Asserts that `conn`, whose statement completed in its first poll, is
/// not poisoned and runs a transaction of its own.
async fn assert_usable<E>(conn: &E, what: &str)
where
    E: AsyncTransactional + AsyncTxConnection,
    E::Error: Debug,
{
    assert!(!conn.owes_lock_release(), "{what}: not poisoned");

    conn.clean().await.expect("cleaned");

    assert!(!conn.is_dirty(), "{what}: clean");

    conn.begin()
        .await
        .expect("usable")
        .rollback()
        .await
        .expect("rolled back");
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

/// A `BEGIN`, a `SAVEPOINT`, the rollback a dropped savepoint owes (sent by
/// `clean`) and a `COMMIT`, each cancelled after its first poll on a fresh
/// connection from `connect`: in flight, it poisons the connection (a
/// cancelled `COMMIT` is not retried, as whether it took effect is unknown,
/// nor an owed `ROLLBACK TO`, which would name a released savepoint);
/// answered, the connection holds what completed.
/// Needs the conformance schema.
pub async fn cancelled_tx_control<E, F>(mut connect: F)
where
    F: AsyncFnMut() -> E,
    E: AsyncTransactional + AsyncTxConnection,
    E::Error: Debug,
{
    until_in_flight("cancelled BEGIN", async |_| {
        let victim = connect().await;

        match poll_once(victim.begin()) {
            Poll::Pending => {
                assert_poisoned(&victim, "BEGIN").await;

                true
            }
            Poll::Ready(tx) => {
                let tx = tx.expect("begun");

                assert!(victim.slot().is_open(), "BEGIN: the transaction is open");

                tx.rollback().await.expect("rolled back");
                assert_usable(&victim, "BEGIN").await;

                false
            }
        }
    })
    .await;

    until_in_flight("cancelled SAVEPOINT", async |_| {
        let victim = connect().await;
        let tx = victim.begin().await.expect("begun");

        let in_flight = match poll_once(tx.begin()) {
            Poll::Pending => true,
            Poll::Ready(savepoint) => {
                savepoint
                    .expect("a savepoint")
                    .rollback()
                    .await
                    .expect("rolled back to it");

                false
            }
        };

        if in_flight {
            drop(tx);
            assert_poisoned(&victim, "SAVEPOINT").await;
        } else {
            tx.rollback().await.expect("rolled back");
            assert_usable(&victim, "SAVEPOINT").await;
        }

        in_flight
    })
    .await;

    until_in_flight("cancelled owed ROLLBACK TO", async |_| {
        let victim = connect().await;
        let tx = victim.begin().await.expect("begun");

        drop(tx.begin().await.expect("a savepoint"));

        let in_flight = match poll_once(victim.clean()) {
            Poll::Pending => true,
            Poll::Ready(cleaned) => {
                cleaned.expect("rolled back to the savepoint");

                false
            }
        };

        if in_flight {
            drop(tx);
            assert_poisoned(&victim, "owed ROLLBACK TO").await;
        } else {
            tx.rollback().await.expect("rolled back");
            assert_usable(&victim, "owed ROLLBACK TO").await;
        }

        in_flight
    })
    .await;

    until_in_flight("cancelled COMMIT", async |n| {
        let victim = connect().await;
        let tx = victim.begin().await.expect("begun");
        let title = format!("cancelled-commit-{n}");

        add(&tx, &title).await;

        match poll_once(tx.commit()) {
            Poll::Pending => {
                assert_poisoned(&victim, "COMMIT").await;

                true
            }
            Poll::Ready(committed) => {
                committed.expect("committed");

                assert!(has(&victim, &title).await, "COMMIT: the write persists");

                assert_usable(&victim, "COMMIT").await;

                false
            }
        }
    })
    .await;
}

/// A `BEGIN` cancelled after its first poll on a connection of `pool`: in
/// flight, the connection is poisoned; answered, the dropped transaction
/// owes only its rollback. Either way the pool closes the connection
/// rather than keep it idle with a transaction open, and the next `begin`
/// and write on the pool behave as if no transaction was open. `pool` must have no other connections in
/// use, and the conformance schema.
pub async fn cancelled_pooled_begin<P>(pool: &P)
where
    P: AsyncPool,
    P::Error: Debug,
{
    until_in_flight("cancelled pooled BEGIN", async |_| {
        let conn = pool.get().await.expect("checked out");
        let open = pool.status().size;
        let in_flight = match poll_once(conn.begin()) {
            Poll::Pending => {
                assert!(conn.owes_lock_release(), "poisoned");

                true
            }
            Poll::Ready(tx) => {
                drop(tx.expect("begun"));

                assert!(!conn.owes_lock_release(), "only the rollback is owed");

                false
            }
        };

        drop(conn);

        assert!(
            pool.status().size < open,
            "closed, not returned to the pool"
        );

        in_flight
    })
    .await;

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

/// Pins the note titled `title` to `pinned`, locking its row.
async fn pin_note<E: AsyncExecutor>(e: &E, title: &str, pinned: bool) -> u64 {
    update::<Note>()
        .apply(&SetPinned {
            pinned: Some(pinned),
        })
        .filter(Note::TITLE.eq(title))
        .affected()
        .execute(e)
        .await
        .expect("update")
}

/// A request cancelled while its pooled transaction holds a row lock: the
/// request future is dropped mid-transaction, so the transaction is dropped
/// without `commit` or `rollback`. The pool closes that connection rather
/// than keep it idle with the transaction open, so the server rolls back
/// at once and `other`, a connection outside the pool, updates the same row
/// without waiting for the pooled connection to be checked out again.
/// `pool` must have no other connections in use, and the conformance schema.
pub async fn cancelled_pooled_row_lock<P, E>(pool: &P, other: &E)
where
    P: AsyncPool,
    P::Error: Debug,
    E: AsyncExecutor,
{
    let _deadline = Deadline::new("cancelled_pooled_row_lock", LOCK_DEADLINE);
    let title = "row-locked-by-a-cancelled-request";
    let open = AtomicU32::new(0);

    add(pool, title).await;

    {
        let mut request = pin!(async {
            let tx = pool.begin().await.expect("begun");

            assert_eq!(pin_note(&tx, title, true).await, 1, "row locked");

            open.store(pool.status().size, Ordering::Release);
            pending::<()>().await;
        });

        poll_fn(|cx| {
            if request.as_mut().poll(cx).is_ready() {
                unreachable!("the request never finishes");
            }

            match open.load(Ordering::Acquire) {
                0 => Poll::Pending,
                _ => Poll::Ready(()),
            }
        })
        .await;
    }

    assert!(
        pool.status().size < open.load(Ordering::Acquire),
        "closed, not kept idle with its transaction open"
    );
    assert_eq!(
        pin_note(other, title, false).await,
        1,
        "the row lock ended with the session"
    );

    let pinned = select::<Note>()
        .filter(Note::TITLE.eq(title))
        .filter(Note::PINNED.eq(true))
        .exists()
        .execute(other)
        .await
        .expect("select");

    assert!(!pinned, "the cancelled update was rolled back");
}
