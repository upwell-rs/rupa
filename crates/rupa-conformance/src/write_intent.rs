//! Read-then-write transactions on two connections to one database. Begun
//! with [`TxOptions::write`], both commit: on SQLite the second waits at
//! `BEGIN IMMEDIATE` for the first, where a deferred `BEGIN` would fail its
//! first write with `SQLITE_BUSY` instead of waiting.

use std::fmt::Debug;
use std::future::Future;
use std::thread;
use std::time::Duration;

use rupa::core::DialectId;
use rupa::prelude::*;
use rupa::{AsyncTransaction, AsyncTransactional, Dialect};
use rupa::{Transaction, Transactional, TxOptions};

use crate::deadline::{Deadline, LOCK_DEADLINE};
use crate::fixture::{NewNote, Note};
use crate::locks::join;

/// How long the first transaction stays open while the second one starts.
const HOLD: Duration = Duration::from_millis(200);

fn note(title: &str) -> NewNote {
    NewNote {
        title: title.into(),
        pinned: false,
    }
}

fn read_notes() -> Query<Vec<Note>> {
    select::<Note>().order_by(Note::ID.asc()).all()
}

fn add_note(title: &str) -> Query<u64> {
    insert::<Note>().value(&note(title)).affected()
}

/// `a` begins with write intent and reads; `b` begins the same way while
/// `a` is open, reads and writes; then `a` writes and commits. Both commit,
/// and both writes are kept. For natively async drivers: `sleep` gives `b`'s
/// `BEGIN` time to reach the database.
pub async fn concurrent_read_then_write<E, S>(a: &E, b: &E, sleep: impl Fn() -> S)
where
    E: AsyncTransactional,
    E::Error: Debug,
    S: Future<Output = ()>,
{
    let _deadline = Deadline::new("concurrent_read_then_write", LOCK_DEADLINE);
    let write = TxOptions::default().write();
    let first = a
        .begin_with(write)
        .await
        .expect("the first transaction begins");

    read_notes().execute(&first).await.expect("the first reads");

    let second = async {
        let tx = b
            .begin_with(write)
            .await
            .expect("the second transaction begins");

        read_notes().execute(&tx).await.expect("the second reads");
        add_note("second")
            .execute(&tx)
            .await
            .expect("the second writes");
        tx.commit().await.expect("the second commits");
    };
    let release = async {
        sleep().await;

        add_note("first")
            .execute(&first)
            .await
            .expect("the first writes");
        first.commit().await.expect("the first commits");
    };

    join(second, release).await;

    let mut titles = titles(read_notes().execute(a).await.expect("select"));

    titles.sort();

    assert_eq!(titles, ["first", "second"]);
}

/// [`concurrent_read_then_write`] on two sync connections, `b` on its own
/// thread. On SQLite, `b` must still be waiting at its `BEGIN` while `a` is
/// open.
pub fn concurrent_read_then_write_sync<E>(a: &E, b: &E)
where
    E: Transactional + Sync,
    E::Error: Debug,
{
    let _deadline = Deadline::new("concurrent_read_then_write_sync", LOCK_DEADLINE);
    let write = TxOptions::default().write();
    let first = a.begin_with(write).expect("the first transaction begins");

    read_notes().execute(&first).expect("the first reads");

    thread::scope(|scope| {
        let second = scope.spawn(|| {
            let tx = b.begin_with(write).expect("the second transaction begins");

            read_notes().execute(&tx).expect("the second reads");
            add_note("second").execute(&tx).expect("the second writes");
            tx.commit().expect("the second commits");
        });

        thread::sleep(HOLD);

        if a.dialect().id() == DialectId::Sqlite {
            assert!(
                !second.is_finished(),
                "the second waits for the first's write lock"
            );
        }

        add_note("first").execute(&first).expect("the first writes");
        first.commit().expect("the first commits");
        second.join().expect("the second transaction finishes");
    });

    let mut titles = titles(read_notes().execute(a).expect("select"));

    titles.sort();

    assert_eq!(titles, ["first", "second"]);
}

fn titles(notes: Vec<Note>) -> Vec<String> {
    notes.into_iter().map(|n| n.title).collect()
}
