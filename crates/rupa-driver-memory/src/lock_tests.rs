use rupa_conformance::deadline::{Deadline, LOCK_DEADLINE};
use rupa_core::lock::sync::{Locking as _, SessionLocking as _};
use rupa_core::lock::{LockKey, LockNamespace};
use rupa_core::tx::{Transaction as _, Transactional as _};

use super::*;

const STACK: LockNamespace = LockNamespace::new("stack");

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
