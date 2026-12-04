use std::time::Duration;

use rupa_conformance::deadline::{Deadline, LOCK_DEADLINE};
use rupa_core::error::TxError;
use rupa_core::lock::sync::{Locking as _, SessionLocking as _};
use rupa_core::lock::{LockKey, LockNamespace};
use rupa_core::sync::{Transaction as _, Transactional as _};

use super::*;

const STACK: LockNamespace = LockNamespace::new("stack");

/// Long enough for a waiter to start waiting; a timeout that must expire.
const SHORT: Duration = Duration::from_millis(50);

fn sessions() -> (LockTable, MemoryDb, MemoryDb) {
    let table = LockTable::new();
    let mut first = MemoryDb::new();
    let mut second = MemoryDb::new();

    first.with_lock_table(table.clone());
    second.with_lock_table(table.clone());

    (table, first, second)
}

#[test]
fn databases_on_one_table_contend() {
    let key = LockKey::new(STACK, 1);
    let (table, first, second) = sessions();

    let held = first.lock_session(key).expect("taken");

    assert!(second.try_lock_session(key).expect("asked").is_none());
    assert_eq!(table.held(), 1);

    drop(held);

    assert!(second.try_lock_session(key).expect("asked").is_some());
}

#[test]
fn separate_tables_do_not_contend() {
    let key = LockKey::new(STACK, 1);
    let first = MemoryDb::new();
    let second = MemoryDb::new();

    let _held = first.lock_session(key).expect("taken");

    assert!(second.try_lock_session(key).expect("asked").is_some());
}

#[test]
fn a_clone_is_another_session_on_the_same_table() {
    let key = LockKey::new(STACK, 1);
    let first = MemoryDb::new();
    let second = first.clone();

    let _held = first.lock_session(key).expect("taken");

    assert!(second.try_lock_session(key).expect("asked").is_none());
}

#[test]
fn locks_are_reentrant_per_session() {
    let key = LockKey::new(STACK, 1);
    let (table, first, second) = sessions();

    let outer = first.lock_session(key).expect("taken");
    let inner = first
        .try_lock_session(key)
        .expect("asked")
        .expect("reentrant");

    drop(inner);

    assert!(second.try_lock_session(key).expect("asked").is_none());

    drop(outer);

    assert_eq!(table.held(), 0);
}

#[test]
fn dropping_a_database_releases_its_locks() {
    let key = LockKey::new(STACK, 1);
    let (table, first, second) = sessions();
    let tx = first.begin().expect("begun");

    tx.lock(key).expect("taken");
    std::mem::forget(tx);
    drop(first);

    assert_eq!(table.held(), 0);
    assert!(second.try_lock_session(key).expect("asked").is_some());
}

#[test]
fn a_blocked_session_waits_for_the_release() {
    let key = LockKey::new(STACK, 1);
    let (table, first, second) = sessions();
    let _deadline = Deadline::new("a_blocked_session_waits_for_the_release", LOCK_DEADLINE);
    let tx = first.begin().expect("begun");

    tx.lock(key).expect("taken");

    std::thread::scope(|scope| {
        let waiter = scope.spawn(|| {
            let tx = second.begin().expect("begun");

            tx.lock(key).expect("taken after the commit");
            tx.commit().expect("committed");
        });

        std::thread::sleep(std::time::Duration::from_millis(50));

        assert!(!waiter.is_finished(), "waits while the key is held");

        tx.commit().expect("committed");
        waiter.join().expect("the waiter finished");
    });

    assert_eq!(table.held(), 0);
}

fn timed_out<T>(result: Result<T, MemoryError>) -> bool {
    matches!(result, Err(MemoryError::Tx(TxError::LockTimeout { .. })))
}

fn poisoned<T>(result: Result<T, MemoryError>) -> bool {
    matches!(result, Err(MemoryError::Tx(TxError::Poisoned)))
}

#[test]
fn a_timed_wait_gives_up_while_the_key_is_held() {
    let key = LockKey::new(STACK, 1);
    let (_table, first, second) = sessions();
    let _deadline = Deadline::new("a_timed_wait_gives_up_while_the_key_is_held", LOCK_DEADLINE);
    let _held = first.lock_session(key).expect("taken");
    let tx = second.begin().expect("begun");

    assert!(timed_out(second.lock_session_with_timeout(key, SHORT)));
    assert!(timed_out(tx.lock_with_timeout(key, SHORT)));
    assert!(
        timed_out(tx.lock_with_timeout(key, Duration::ZERO)),
        "a zero timeout is a try"
    );

    tx.commit()
        .expect("the transaction survives a timed-out wait");
}

#[test]
fn a_timed_wait_takes_the_key_when_it_is_released() {
    let key = LockKey::new(STACK, 1);
    let (table, first, second) = sessions();
    let _deadline = Deadline::new(
        "a_timed_wait_takes_the_key_when_it_is_released",
        LOCK_DEADLINE,
    );
    let held = first.lock_session(key).expect("taken");

    std::thread::scope(|scope| {
        let waiter = scope.spawn(|| {
            let tx = second.begin().expect("begun");

            tx.lock_with_timeout(key, LOCK_DEADLINE / 2)
                .expect("taken after the release");
            tx.commit().expect("committed");
        });

        std::thread::sleep(SHORT);
        drop(held);
        waiter.join().expect("the waiter finished");
    });

    assert_eq!(table.held(), 0);
}

#[test]
fn timeouts_past_the_longest_wait_are_refused_before_waiting() {
    let key = LockKey::new(STACK, 1);
    let (table, db, _) = sessions();
    let too_long = rupa_core::lock::MAX_LOCK_TIMEOUT + Duration::from_millis(1);
    let too_long_error = |result: Result<_, MemoryError>| {
        matches!(
            result,
            Err(MemoryError::Tx(TxError::LockTimeoutTooLong { .. }))
        )
    };
    let tx = db.begin().expect("begun");

    assert!(too_long_error(
        db.lock_session_with_timeout(key, too_long).map(drop)
    ));
    assert!(too_long_error(
        tx.lock_with_timeout(key, too_long).map(drop)
    ));
    assert_eq!(table.held(), 0, "nothing was taken");

    tx.commit().expect("nothing was sent, so nothing aborted");
    let _free = db
        .try_lock_session(key)
        .expect("the connection is not poisoned")
        .expect("free");
}

#[test]
fn a_new_lock_table_starts_a_clean_session() {
    let key = LockKey::new(STACK, 1);
    let (_table, mut db, _) = sessions();

    rupa_core::sync::TxConnection::poison(&db);
    db.with_lock_table(LockTable::new());

    assert!(!rupa_core::sync::TxConnection::is_dirty(&db));
    assert!(
        db.try_lock_session(key).expect("not poisoned").is_some(),
        "the old session's state is gone with it"
    );
}

#[cfg(feature = "async")]
mod asynchronous {
    use std::future::Future;
    use std::pin::pin;
    use std::task::{Context, Waker};

    use rupa_core::asynchronous::{Transaction as _, Transactional as _, TxConnection as _};
    use rupa_core::lock::asynchronous::{Locking as _, SessionLocking as _};

    use super::*;
    use crate::AsyncMemoryDb;

    fn sessions() -> (LockTable, AsyncMemoryDb, AsyncMemoryDb) {
        let (table, first, second) = super::sessions();

        (table, first.into_async(), second.into_async())
    }

    /// Polls `future` once, then drops it: a cancellation in flight.
    fn cancel_after_one_poll<F: Future>(future: F) {
        let mut future = pin!(future);
        let mut cx = Context::from_waker(Waker::noop());

        assert!(
            future.as_mut().poll(&mut cx).is_pending(),
            "the operation is in flight"
        );
    }

    #[test]
    fn a_cancelled_session_acquire_poisons_the_connection() {
        let key = LockKey::new(STACK, 1);
        let (table, first, second) = sessions();
        let _deadline = Deadline::new(
            "a_cancelled_session_acquire_poisons_the_connection",
            LOCK_DEADLINE,
        );
        let held = pollster::block_on(first.lock_session(key)).expect("taken");

        cancel_after_one_poll(second.lock_session(key));

        assert!(second.is_dirty(), "the pool must clean it");
        assert!(
            poisoned(pollster::block_on(second.clean())),
            "cleaning fails, so the pool discards it"
        );
        assert!(
            poisoned(pollster::block_on(second.try_lock_session(STACK.key(2)))),
            "later statements fail"
        );
        assert!(poisoned(pollster::block_on(second.begin())));

        pollster::block_on(held.unlock()).expect("released");

        assert_eq!(table.held(), 0, "nothing was released on a guess");
        assert!(!first.is_dirty(), "the other session is unaffected");
    }

    #[test]
    fn a_cancelled_timed_acquire_poisons_the_connection() {
        let key = LockKey::new(STACK, 1);
        let (_table, first, second) = sessions();
        let _deadline = Deadline::new(
            "a_cancelled_timed_acquire_poisons_the_connection",
            LOCK_DEADLINE,
        );
        let _held = pollster::block_on(first.lock_session(key)).expect("taken");

        cancel_after_one_poll(second.lock_session_with_timeout(key, LOCK_DEADLINE));

        assert!(poisoned(pollster::block_on(second.clean())));
    }

    /// Cancels a transaction `lock` (timed, or not) on `second` while
    /// `first` holds the key. The memory backend emulates transaction scope
    /// with session locks, as MySQL does, so it follows the session rule:
    /// the connection is poisoned, and nothing is released on a guess.
    fn cancelled_transaction_lock_poisons(name: &'static str, timeout: Option<Duration>) {
        let key = LockKey::new(STACK, 1);
        let (table, first, second) = sessions();
        let _deadline = Deadline::new(name, LOCK_DEADLINE);
        let held = pollster::block_on(first.lock_session(key)).expect("taken");
        let tx = pollster::block_on(second.begin()).expect("begun");

        match timeout {
            None => cancel_after_one_poll(tx.lock(key)),
            Some(timeout) => cancel_after_one_poll(tx.lock_with_timeout(key, timeout)),
        }

        assert!(
            poisoned(pollster::block_on(tx.try_lock(STACK.key(2)))),
            "the enclosing transaction fails"
        );
        assert!(poisoned(pollster::block_on(tx.commit())));
        assert!(second.is_dirty(), "the pool must clean it");
        assert!(
            poisoned(pollster::block_on(second.clean())),
            "cleaning fails, so the pool discards it"
        );

        pollster::block_on(held.unlock()).expect("released");

        assert_eq!(table.held(), 0);
    }

    #[test]
    fn a_cancelled_transaction_lock_poisons_the_connection() {
        cancelled_transaction_lock_poisons(
            "a_cancelled_transaction_lock_poisons_the_connection",
            None,
        );
    }

    #[test]
    fn a_cancelled_timed_transaction_lock_poisons_the_connection() {
        cancelled_transaction_lock_poisons(
            "a_cancelled_timed_transaction_lock_poisons_the_connection",
            Some(LOCK_DEADLINE),
        );
    }

    #[test]
    fn a_dropped_guard_defers_its_release_without_poisoning() {
        let key = LockKey::new(STACK, 1);
        let (table, first, second) = sessions();

        drop(pollster::block_on(first.lock_session(key)).expect("taken"));

        assert!(!first.is_dirty());
        assert_eq!(table.held(), 0);
        assert!(
            pollster::block_on(second.try_lock_session(key))
                .expect("asked")
                .is_some()
        );
    }

    #[test]
    fn a_timed_wait_gives_up_while_the_key_is_held() {
        let key = LockKey::new(STACK, 1);
        let (_table, first, second) = sessions();
        let _deadline = Deadline::new(
            "async::a_timed_wait_gives_up_while_the_key_is_held",
            LOCK_DEADLINE,
        );
        let _held = pollster::block_on(first.lock_session(key)).expect("taken");

        assert!(timed_out(pollster::block_on(
            second.lock_session_with_timeout(key, SHORT)
        )));

        pollster::block_on(async {
            let tx = second.begin().await.expect("begun");

            assert!(timed_out(tx.lock_with_timeout(key, SHORT).await));

            tx.commit()
                .await
                .expect("the transaction survives a timed-out wait");
        });

        assert!(!second.is_dirty());
    }

    #[test]
    fn a_timed_wait_takes_the_key_when_it_is_released() {
        let key = LockKey::new(STACK, 1);
        let (table, first, second) = sessions();
        let _deadline = Deadline::new(
            "async::a_timed_wait_takes_the_key_when_it_is_released",
            LOCK_DEADLINE,
        );
        let held = pollster::block_on(first.lock_session(key)).expect("taken");

        std::thread::scope(|scope| {
            let waiter = scope.spawn(|| {
                pollster::block_on(second.lock_session_with_timeout(key, LOCK_DEADLINE / 2))
                    .map(drop)
                    .expect("taken after the release");
            });

            std::thread::sleep(SHORT);
            pollster::block_on(held.unlock()).expect("released");
            waiter.join().expect("the waiter finished");
        });

        assert_eq!(table.held(), 0);
    }

    #[test]
    fn a_waiter_registers_once_and_leaves_when_cancelled() {
        let key = LockKey::new(STACK, 1);
        let (table, first, second) = sessions();
        let _deadline = Deadline::new(
            "a_waiter_registers_once_and_leaves_when_cancelled",
            LOCK_DEADLINE,
        );
        let held = pollster::block_on(first.lock_session(key)).expect("taken");

        {
            let mut wait = pin!(second.lock_session(key));
            let mut cx = Context::from_waker(Waker::noop());

            for _ in 0..3 {
                assert!(wait.as_mut().poll(&mut cx).is_pending());
            }

            assert_eq!(
                table.waiting(),
                1,
                "the same waker is kept, not pushed again"
            );
        }

        assert_eq!(
            table.waiting(),
            0,
            "a cancelled wait leaves no waker behind"
        );

        pollster::block_on(held.unlock()).expect("released");
    }
}

#[test]
fn a_timer_thread_failure_keeps_the_os_error() {
    let refused = std::io::Error::from(std::io::ErrorKind::OutOfMemory);

    let error = MemoryError::LockTimer(rupa_core::error::Shared::new(refused));
    let source = std::error::Error::source(&error)
        .and_then(|source| source.downcast_ref::<std::io::Error>())
        .map(std::io::Error::kind);

    assert_eq!(source, Some(std::io::ErrorKind::OutOfMemory));
    assert_eq!(
        error.to_string(),
        "could not start the advisory-lock timer thread: out of memory"
    );
}
