//! Advisory-lock cases: two connections (sessions) to one database contend
//! for the same keys. Each case uses keys of its own, so a case that fails
//! midway cannot hold up the next.

use std::cell::Cell;
use std::fmt::Debug;
use std::future::{Future, poll_fn};
use std::pin::pin;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use rupa::core::{Capability, DialectId};
use rupa::lock::{LockKey, LockNamespace};
use rupa::{AsyncTransaction, AsyncTransactional, AsyncTxConnection, Dialect};
use rupa::{Transaction, Transactional, TxConnection, TxError};

use crate::deadline::{Deadline, LOCK_DEADLINE};

const CONFORMANCE: LockNamespace = LockNamespace::new("conformance");

/// A timed wait that must run out. Shorter than the waits in
/// [`lock_waits`] and [`lock_waits_sync`], which run after it on the same
/// connections: a `lock_timeout` that outlived its wait would fail them.
const TIMEOUT: Duration = Duration::from_millis(100);

fn key(case: &str, n: u32) -> LockKey {
    CONFORMANCE.key(format!("{case}/{n}"))
}

/// Whether `result` is `TxError::LockTimeout`.
fn timed_out<T, E: Debug>(result: Result<T, E>) -> bool {
    matches!(&result, Err(e) if format!("{e:?}").contains("LockTimeout"))
}

/// Runs every lock case on `a` and `b`, two connections to one database.
/// On an engine without advisory locks (SQLite) it checks that they are
/// refused instead.
pub async fn run_locks<E>(a: &E, b: &E)
where
    E: AsyncTransactional + AsyncTxConnection,
    E::Error: From<TxError> + Debug,
{
    let _deadline = Deadline::new("run_locks", LOCK_DEADLINE);

    if !a.dialect().supports(Capability::AdvisoryLocks) {
        refused(a).await;

        return;
    }

    macro_rules! cases {
        ($($case:ident),* $(,)?) => {$(
            eprintln!("conformance {}", stringify!($case));
            $case(a, b).await;
        )*};
    }

    cases!(
        lock_contends_until_commit,
        lock_is_released_on_rollback,
        lock_is_released_on_drop,
        different_keys_do_not_serialize,
        lock_follows_savepoints,
        session_lock_outlives_transactions,
        session_lock_is_released_on_drop,
        timed_waits_give_up,
    );
}

async fn refused<E>(a: &E)
where
    E: AsyncTransactional + AsyncTxConnection,
    E::Error: From<TxError> + Debug,
{
    use rupa::lock::asynchronous::{Locking as _, SessionLocking as _};

    let k = key("refused", 0);
    let tx = a.begin().await.expect("begun");
    let locked = tx.try_lock(k).await.map(|_| ());
    let session = a.try_lock_session(k).await.map(|_| ());

    for result in [locked, session] {
        let error = format!("{:?}", result.expect_err("refused"));

        assert!(error.contains("AdvisoryLocks"), "{error}");
    }

    tx.rollback().await.expect("rolled back");
}

/// Whether `b` can take `k` right now, in a transaction of its own.
async fn free<E>(b: &E, k: LockKey) -> bool
where
    E: AsyncTransactional,
    E::Error: From<TxError> + Debug,
{
    use rupa::lock::asynchronous::Locking as _;

    let tx = b.begin().await.expect("begun");
    let taken = tx.try_lock(k).await.expect("asked").is_some();

    tx.commit().await.expect("committed");

    taken
}

async fn lock_contends_until_commit<E>(a: &E, b: &E)
where
    E: AsyncTransactional + AsyncTxConnection,
    E::Error: From<TxError> + Debug,
{
    use rupa::lock::asynchronous::Locking as _;

    let k = key("commit", 0);
    let tx = a.begin().await.expect("begun");

    assert_eq!(tx.lock(k).await.expect("taken").key(), k);
    assert!(tx.try_lock(k).await.expect("asked").is_some(), "reentrant");
    assert!(!free(b, k).await, "held by the other session");

    tx.commit().await.expect("committed");

    assert!(free(b, k).await, "released on commit");
}

async fn lock_is_released_on_rollback<E>(a: &E, b: &E)
where
    E: AsyncTransactional + AsyncTxConnection,
    E::Error: From<TxError> + Debug,
{
    use rupa::lock::asynchronous::Locking as _;

    let k = key("rollback", 0);
    let tx = a.begin().await.expect("begun");

    tx.try_lock(k).await.expect("asked").expect("taken");

    assert!(!free(b, k).await);

    tx.rollback().await.expect("rolled back");

    assert!(free(b, k).await, "released on rollback");
}

async fn lock_is_released_on_drop<E>(a: &E, b: &E)
where
    E: AsyncTransactional + AsyncTxConnection,
    E::Error: From<TxError> + Debug,
{
    use rupa::lock::asynchronous::Locking as _;

    let k = key("drop", 0);
    let tx = a.begin().await.expect("begun");

    tx.lock(k).await.expect("taken");
    drop(tx);
    a.clean().await.expect("the deferred rollback was sent");

    assert!(
        free(b, k).await,
        "released when the transaction was dropped"
    );
}

async fn different_keys_do_not_serialize<E>(a: &E, b: &E)
where
    E: AsyncTransactional + AsyncTxConnection,
    E::Error: From<TxError> + Debug,
{
    use rupa::lock::asynchronous::Locking as _;

    let (first, second) = (key("keys", 0), key("keys", 1));
    let ta = a.begin().await.expect("begun");
    let tb = b.begin().await.expect("begun");

    ta.lock(first).await.expect("taken");

    assert!(tb.try_lock(second).await.expect("asked").is_some());
    assert!(tb.try_lock(first).await.expect("asked").is_none());
    assert!(ta.try_lock(second).await.expect("asked").is_none());

    ta.commit().await.expect("committed");
    tb.commit().await.expect("committed");
}

async fn lock_follows_savepoints<E>(a: &E, b: &E)
where
    E: AsyncTransactional + AsyncTxConnection,
    E::Error: From<TxError> + Debug,
{
    use rupa::lock::asynchronous::Locking as _;

    let (outer, rolled_back, released) = (
        key("savepoint", 0),
        key("savepoint", 1),
        key("savepoint", 2),
    );
    let tx = a.begin().await.expect("begun");

    tx.lock(outer).await.expect("taken");

    let savepoint = tx.begin().await.expect("savepoint");

    savepoint.lock(rolled_back).await.expect("taken");
    savepoint.rollback().await.expect("rolled back");

    assert!(
        free(b, rolled_back).await,
        "a rolled-back savepoint releases its locks"
    );

    let savepoint = tx.begin().await.expect("savepoint");

    savepoint.lock(released).await.expect("taken");
    savepoint.commit().await.expect("released");

    assert!(
        !free(b, released).await,
        "a released savepoint's locks belong to the transaction"
    );
    assert!(!free(b, outer).await);

    tx.commit().await.expect("committed");

    assert!(free(b, outer).await && free(b, released).await);
}

async fn session_lock_outlives_transactions<E>(a: &E, b: &E)
where
    E: AsyncTransactional + AsyncTxConnection,
    E::Error: From<TxError> + Debug,
{
    use rupa::lock::asynchronous::SessionLocking as _;

    let k = key("session", 0);
    let guard = a.lock_session(k).await.expect("taken");

    assert_eq!(guard.key(), k);
    assert!(b.try_lock_session(k).await.expect("asked").is_none());

    a.begin()
        .await
        .expect("begun")
        .commit()
        .await
        .expect("committed");

    assert!(!free(b, k).await, "a session lock outlives transactions");

    guard.unlock().await.expect("unlocked");

    let theirs = b.try_lock_session(k).await.expect("asked").expect("free");

    theirs.unlock().await.expect("unlocked");
}

async fn session_lock_is_released_on_drop<E>(a: &E, b: &E)
where
    E: AsyncTransactional + AsyncTxConnection,
    E::Error: From<TxError> + Debug,
{
    use rupa::lock::asynchronous::SessionLocking as _;

    let k = key("session-drop", 0);
    let guard = a.lock_session(k).await.expect("taken");

    drop(guard);
    a.clean().await.expect("the deferred release was sent");

    assert!(free(b, k).await, "released when the guard was dropped");
}

async fn timed_waits_give_up<E>(a: &E, b: &E)
where
    E: AsyncTransactional + AsyncTxConnection,
    E::Error: From<TxError> + Debug,
{
    use rupa::lock::asynchronous::{Locking as _, SessionLocking as _};

    let (k, other) = (key("timeout", 0), key("timeout", 1));
    let holder = a.begin().await.expect("begun");

    holder.lock(k).await.expect("taken");

    let tx = b.begin().await.expect("begun");

    assert!(timed_out(tx.lock_with_timeout(k, TIMEOUT).await));

    tx.lock_with_timeout(other, TIMEOUT)
        .await
        .expect("a free key is taken at once");
    tx.commit()
        .await
        .expect("the transaction survives a timed-out wait");

    assert!(timed_out(b.lock_session_with_timeout(k, TIMEOUT).await));
    assert!(free(b, other).await, "released with its transaction");

    holder.commit().await.expect("committed");

    let guard = b
        .lock_session_with_timeout(k, TIMEOUT)
        .await
        .expect("taken once free");

    guard.unlock().await.expect("unlocked");
}

/// Polls `first` and `second` together until both finish.
pub(crate) async fn join<A: Future, B: Future>(first: A, second: B) -> (A::Output, B::Output) {
    let (mut first, mut second) = (pin!(first), pin!(second));
    let (mut a, mut b) = (None, None);

    poll_fn(|cx| {
        if a.is_none()
            && let Poll::Ready(out) = first.as_mut().poll(cx)
        {
            a = Some(out);
        }

        if b.is_none()
            && let Poll::Ready(out) = second.as_mut().poll(cx)
        {
            b = Some(out);
        }

        if a.is_some() && b.is_some() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;

    (a.expect("finished"), b.expect("finished"))
}

/// A blocking `lock` on `b` waits while `a` holds the key, then takes it
/// once `a` commits (and does not time out: run after [`run_locks`], it
/// checks that no timed wait left its `lock_timeout` behind). For natively async drivers: `sleep` gives `b`'s
/// statement time to reach the server.
pub async fn lock_waits<E, S>(a: &E, b: &E, sleep: impl Fn() -> S)
where
    E: AsyncTransactional,
    E::Error: From<TxError> + Debug,
    S: Future<Output = ()>,
{
    use rupa::lock::asynchronous::Locking as _;

    let _deadline = Deadline::new("lock_waits", LOCK_DEADLINE);
    let k = key("wait", 0);
    let taken = Cell::new(false);
    let holder = a.begin().await.expect("begun");

    holder.lock(k).await.expect("taken");

    let waiter = async {
        let tx = b.begin().await.expect("begun");

        tx.lock(k).await.expect("taken after the commit");
        taken.set(true);
        tx.commit().await.expect("committed");
    };
    let release = async {
        sleep().await;

        assert!(!taken.get(), "waits while the key is held");

        holder.commit().await.expect("committed");
    };

    join(waiter, release).await;

    assert!(taken.get());
}

/// A transaction `lock` on `victim` cancelled while `holder` holds the key.
/// Where transaction scope is emulated with session locks (MySQL, memory)
/// the lock may or may not have been taken, so `victim` is poisoned: `clean`
/// fails and its pool would discard it. PostgreSQL scopes the lock to the
/// transaction itself, so nothing is poisoned. `victim` is consumed: a
/// cancelled statement leaves it unusable either way.
///
/// For natively async drivers only: the holder keeps the key, so the
/// victim's statement cannot be answered and its first poll is always
/// pending. A sync driver behind `Blocking` would block in that poll.
pub async fn cancelled_lock<E>(holder: &E, victim: E)
where
    E: AsyncTransactional + AsyncTxConnection,
    E::Error: From<TxError> + Debug,
{
    use rupa::lock::asynchronous::{Locking as _, SessionLocking as _};

    let _deadline = Deadline::new("cancelled_lock", LOCK_DEADLINE);
    let k = key("cancelled", 0);
    let emulated = holder.dialect().id() != DialectId::Postgres;
    let held = holder.lock_session(k).await.expect("taken");
    let tx = victim.begin().await.expect("begun");

    {
        let mut lock = pin!(tx.lock(k));
        let mut cx = Context::from_waker(Waker::noop());

        assert!(
            lock.as_mut().poll(&mut cx).is_pending(),
            "waits while the key is held"
        );
    }

    assert_eq!(
        victim.is_dirty(),
        emulated,
        "poisoned exactly where transaction scope is emulated"
    );

    if emulated {
        let error = format!("{:?}", victim.clean().await.expect_err("poisoned"));

        assert!(error.contains("Poisoned"), "{error}");
    }

    drop(tx);
    drop(victim);
    held.unlock().await.expect("unlocked");
}

/// An `unlock` on `victim` cancelled after its release was sent: whether
/// the session still holds the key is unknown, so `victim` is poisoned and
/// `clean` fails. `victim` is consumed.
///
/// For natively async drivers only: their first poll sends the release and
/// then waits for the server's answer. A sync driver behind `Blocking`
/// would answer in that poll.
pub async fn cancelled_unlock<E>(victim: E)
where
    E: AsyncTxConnection,
    E::Error: From<TxError> + Debug,
{
    use rupa::lock::asynchronous::SessionLocking as _;

    let _deadline = Deadline::new("cancelled_unlock", LOCK_DEADLINE);
    let guard = victim
        .lock_session(key("cancelled-unlock", 0))
        .await
        .expect("taken");

    {
        let mut unlock = pin!(guard.unlock());
        let mut cx = Context::from_waker(Waker::noop());

        assert!(
            unlock.as_mut().poll(&mut cx).is_pending(),
            "sent, and waiting for the answer"
        );
    }

    assert!(victim.is_dirty(), "a release in flight poisons");

    let error = format!("{:?}", victim.clean().await.expect_err("poisoned"));

    assert!(error.contains("Poisoned"), "{error}");
}

/// A connection of `pool` dropped while it owes a session-lock release is
/// closed, not kept idle holding the lock: `other`, a connection outside
/// the pool, takes the key without that connection being checked out
/// again. `pool` must have no other connections in use.
pub async fn dropped_pooled_lock<P, E>(pool: &P, other: &E)
where
    P: rupa::AsyncPool,
    P::Error: Debug,
    E: AsyncTxConnection,
    E::Error: From<TxError> + Debug,
{
    use rupa::lock::asynchronous::SessionLocking as _;

    let _deadline = Deadline::new("dropped_pooled_lock", LOCK_DEADLINE);
    let k = key("dropped-pooled", 0);
    let before = pool.status().size;

    {
        let conn = pool.get().await.expect("checked out");

        drop(conn.lock_session(k).await.expect("taken"));

        assert!(conn.is_dirty(), "the release is owed");
    }

    assert!(
        pool.status().size < before.max(1),
        "closed, not returned to the pool"
    );

    // The server frees the key once it notices the closed session.
    other
        .lock_session_with_timeout(k, LOCK_DEADLINE / 2)
        .await
        .expect("the closed session freed the key")
        .unlock()
        .await
        .expect("unlocked");
}

/// A contended `try_lock_session` on a connection of `pool` takes nothing,
/// so the connection owes nothing and the pool keeps it: `other`, a
/// connection outside the pool, holds the key meanwhile.
pub async fn contended_pooled_try<P, E>(pool: &P, other: &E)
where
    P: rupa::AsyncPool,
    P::Error: Debug,
    E: AsyncTxConnection,
    E::Error: From<TxError> + Debug,
{
    use rupa::lock::asynchronous::SessionLocking as _;

    let _deadline = Deadline::new("contended_pooled_try", LOCK_DEADLINE);
    let k = key("contended-pooled", 0);
    let held = other.lock_session(k).await.expect("taken");
    let open;

    {
        let conn = pool.get().await.expect("checked out");

        open = pool.status().size;

        assert!(
            conn.try_lock_session(k).await.expect("asked").is_none(),
            "held by the other session"
        );
        assert!(!conn.owes_lock_release(), "nothing was taken");
    }

    assert_eq!(pool.status().size, open, "returned to the pool, not closed");

    held.unlock().await.expect("unlocked");
}

/// A transaction on a connection of `pool` dropped while it holds a `lock`:
/// the lock is held until the owed rollback is sent (MySQL's emulated one,
/// a session `GET_LOCK`, even after it), so the connection is closed, not
/// kept idle holding the lock, and `other`, a connection outside the pool,
/// takes the key without it being checked out again. A dropped transaction
/// without advisory locks is closed too: it may hold row locks.
/// `pool` must have no other connections in use.
pub async fn dropped_pooled_tx_lock<P, E>(pool: &P, other: &E)
where
    P: rupa::AsyncPool,
    P::Error: Debug,
    E: AsyncTxConnection,
    E::Error: From<TxError> + Debug,
{
    use rupa::lock::asynchronous::{Locking as _, SessionLocking as _};

    let _deadline = Deadline::new("dropped_pooled_tx_lock", LOCK_DEADLINE);
    let k = key("dropped-pooled-tx", 0);
    let tx = pool.begin().await.expect("begun");
    let open = pool.status().size;

    drop(tx);

    assert!(
        pool.status().size < open,
        "an open transaction is closed, not kept idle"
    );

    let tx = pool.begin().await.expect("begun");
    let open = pool.status().size;

    tx.lock(k).await.expect("taken");
    drop(tx);

    assert!(
        pool.status().size < open,
        "closed, not returned to the pool"
    );

    // The server frees the key once it notices the closed session.
    other
        .lock_session_with_timeout(k, LOCK_DEADLINE / 2)
        .await
        .expect("the closed session freed the key")
        .unlock()
        .await
        .expect("unlocked");
}

/// The sync API on two sync connections: timed waits give up, a blocking
/// `lock` on `b`'s thread waits while `a` holds the key (longer than
/// the timed waits, so it fails if a timeout outlived its wait), and session
/// guards contend.
pub fn lock_waits_sync<E>(a: &E, b: &E)
where
    E: Transactional + TxConnection + Sync,
    E::Error: From<TxError> + Debug,
{
    use rupa::lock::sync::{Locking as _, SessionLocking as _};

    let _deadline = Deadline::new("lock_waits_sync", LOCK_DEADLINE);
    let k = key("timeout-sync", 0);
    let holder = a.begin().expect("begun");

    holder.lock(k).expect("taken");

    let tx = b.begin().expect("begun");

    assert!(timed_out(tx.lock_with_timeout(k, TIMEOUT)));

    tx.commit()
        .expect("the transaction survives a timed-out wait");

    assert!(timed_out(b.lock_session_with_timeout(k, TIMEOUT)));

    holder.commit().expect("committed");
    b.lock_session_with_timeout(k, TIMEOUT)
        .expect("taken once free")
        .unlock()
        .expect("unlocked");

    let k = key("wait-sync", 0);
    let holder = a.begin().expect("begun");

    holder.lock(k).expect("taken");

    std::thread::scope(|scope| {
        let waiter = scope.spawn(|| {
            let tx = b.begin().expect("begun");

            tx.lock(k).expect("taken after the commit");
            tx.commit().expect("committed");
        });

        std::thread::sleep(Duration::from_millis(200));

        assert!(!waiter.is_finished(), "waits while the key is held");

        holder.commit().expect("committed");
        waiter.join().expect("the waiter finished");
    });

    let k = key("session-sync", 0);
    let guard = a.lock_session(k).expect("taken");

    assert!(b.try_lock_session(k).expect("asked").is_none());

    drop(guard);

    let theirs = b
        .try_lock_session(k)
        .expect("asked")
        .expect("released on drop");

    theirs.unlock().expect("unlocked");
}
