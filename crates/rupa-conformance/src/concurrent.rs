//! Upserts under concurrent writers, on real databases: each writer has its
//! own connection and its own thread. Reading first and then inserting or
//! updating loses updates or fails on the unique key here; an upsert does
//! neither.

use std::sync::Barrier;
use std::thread;
use std::time::Duration;

use rupa::core::ir::ExprNode;
use rupa::excluded;
use rupa::prelude::*;
use rupa::sync::{Executor, Transaction, Transactional};

use crate::fixture::{NewSetting, Setting};

/// `hits = settings.hits + excluded.hits`: a counter only an atomic upsert
/// keeps exact. Raw SQL, so not for the memory backend.
fn bump(row: &NewSetting) -> Query<u64> {
    let existing = Expr::<i64>::from_node(ExprNode::Column(Setting::HITS.column_ref()));

    insert::<Setting>()
        .values(row)
        .on_conflict((Setting::STACK, Setting::KEY))
        .do_update_set(Setting::HITS.to(Expr::<i64>::raw_op(
            "+",
            existing,
            excluded(Setting::HITS),
        )))
        .affected()
}

/// How often a statement the database aborted as a deadlock victim runs
/// again before the case fails.
const DEADLOCK_RETRIES: usize = 10;

/// Runs [`bump`] on `writer`, again while `deadlock` says the database
/// aborted it as a deadlock victim (which rolls the statement back), at most
/// [`DEADLOCK_RETRIES`] times.
fn bump_retried<E: Executor>(
    writer: &E,
    row: &NewSetting,
    deadlock: &(impl Fn(&E::Error) -> bool + Sync),
    context: &str,
) {
    for attempt in 0.. {
        match bump(row).execute(writer) {
            Ok(_) => return,
            Err(e) if attempt < DEADLOCK_RETRIES && deadlock(&e) => {}
            Err(e) => panic!("{context}: {e}"),
        }
    }
}

fn hits<E: Executor>(e: &E) -> Vec<i64> {
    select::<Setting>()
        .all()
        .execute(e)
        .expect("select settings")
        .into_iter()
        .map(|s| s.hits)
        .collect()
}

/// Runs both concurrent-writer checks on `writers`, one connection each,
/// on an empty `settings` table (at least two writers).
///
/// 1. Interleaved: the first writer inserts the key inside an open
///    transaction; the second upserts the same key while that transaction
///    is still open, waits for its commit, then updates the committed row
///    rather than failing on the unique key.
/// 2. Hammer: every writer bumps one counter `rounds` times at once; no
///    statement fails and no increment is lost.
///
/// `deadlock` says whether an error is the database aborting a statement as
/// a deadlock victim, which is retried a bounded number of times. MySQL's
/// `ON DUPLICATE KEY UPDATE` on a table with several unique indexes takes
/// gap locks that can deadlock under concurrency (error 1213); PostgreSQL's
/// upsert does not, so it passes `|_| false`.
pub fn run_concurrent_upserts<E>(
    writers: &[E],
    rounds: i64,
    deadlock: impl Fn(&E::Error) -> bool + Sync,
) where
    E: Transactional + Sync,
{
    let [first, second, ..] = writers else {
        panic!("concurrent upserts need at least two writers");
    };
    let row = NewSetting::new("prod", "hits", "counter");

    let started = Barrier::new(2);
    thread::scope(|s| {
        s.spawn(|| {
            let tx = first.begin().expect("begin");
            bump(&row).execute(&tx).expect("upsert in a transaction");
            started.wait();
            thread::sleep(Duration::from_millis(200));
            tx.commit().expect("commit");
        });
        s.spawn(|| {
            started.wait();
            bump_retried(
                second,
                &row,
                &deadlock,
                "an upsert waits for the open insert, then updates",
            );
        });
    });
    assert_eq!(hits(first), [2], "both writers counted, one row");

    let writers_n = i64::try_from(writers.len()).expect("a few writers");
    thread::scope(|s| {
        for writer in writers {
            s.spawn(|| {
                for _ in 0..rounds {
                    bump_retried(writer, &row, &deadlock, "concurrent upsert");
                }
            });
        }
    });
    assert_eq!(
        hits(first),
        [2 + writers_n * rounds],
        "no increment is lost and no duplicate row appears"
    );
}
