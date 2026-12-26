//! The first row or batch, which opening a cursor reads: a query that fails
//! on it, and a statement run beside the cursor right after it.

use std::num::NonZeroUsize;

use rupa::core::{Expect, RowCursor as _, SqlType, Value};
use rupa::prelude::*;
use rupa::sync::{Portal, Transaction, Transactional, TxConnection};
use rupa_conformance::Note;
use rupa_driver_postgres::{PgError, PgExecutor};

use crate::{TWO, add, divided_by_zero, last_statement, open_cursors};

/// A view of one row, whose `share` divides by a column that is 0.
const SHARES: &str = "CREATE TABLE divisors (id bigint PRIMARY KEY, by bigint NOT NULL); \
     INSERT INTO divisors VALUES (1, 0); \
     CREATE VIEW shares AS SELECT id, 1 / by AS share FROM divisors";

/// A row of the `shares` view.
#[derive(Debug, Entity)]
#[entity(table = "shares")]
struct Share {
    #[id]
    id: i64,
    share: i64,
}

/// A query the server fails to run for its first row does not open a
/// cursor, and its stream yields the error once. Its prepared statement is
/// not kept. The server closes a declared cursor itself, so no `CLOSE`
/// follows the failed `FETCH`.
pub fn a_query_that_fails_on_its_first_row_fails_to_open(
    exec: &PgExecutor,
    observer: &mut postgres::Client,
    pid: i32,
) {
    let query = || select::<Share>().order_by(Share::ID.asc());

    observer.batch_execute(SHARES).expect("create the view");
    exec.statement_cache().clear();

    let opened = exec
        .cursor(query().all().into_statement(), Expect::Many, None)
        .map(drop);
    let rows: Vec<Result<Share, PgError>> = query().streamed().execute(&exec).collect();

    assert!(divided_by_zero(&opened), "{opened:?}");
    assert!(
        matches!(&rows[..], [row] if divided_by_zero(row)),
        "{rows:?}"
    );
    assert_eq!(
        exec.statement_cache().len(),
        0,
        "a failed statement is kept"
    );
    assert!(!exec.is_dirty());

    let tx = exec.begin().expect("begin");
    let batches: Vec<_> = query().batches(TWO).execute(&tx).collect();
    let last = last_statement(observer, pid);

    assert!(
        matches!(&batches[..], [batch] if divided_by_zero(batch)),
        "{batches:?}"
    );
    assert!(last.starts_with("FETCH 2 FROM \"rupa_"), "{last}");
    assert_eq!(
        exec.statement_cache().len(),
        0,
        "a failed statement is kept"
    );
    tx.rollback().expect("roll back the failed transaction");
    assert_eq!(open_cursors(exec), 0);
}

/// The ids of the notes, read through a cursor of `e` with the same query
/// run beside it after the first read, and what that query answered.
fn read_around(e: &impl Portal, batch: Option<NonZeroUsize>) -> (Vec<i64>, Vec<i64>) {
    let notes = select::<Note>().order_by(Note::ID.asc()).all();
    let statement = notes.statement().clone();
    let mut cursor = e.cursor(statement, Expect::Many, batch).expect("opens");
    let mut read = Vec::new();
    let mut beside = None;

    loop {
        let id = cursor.next_row().map(|row| {
            row.expect("a row")
                .get(0, SqlType::I64)
                .expect("an id is a bigint")
        });

        if beside.is_none() {
            let outcome = cursor
                .run_beside(notes.statement(), notes.expect())
                .expect("the cursor runs statements")
                .expect("it runs");

            beside = Some(outcome.decode_for(&notes).expect("notes"));
        }

        match id {
            Some(Value::I64(id)) => read.push(id),
            Some(other) => panic!("an id is a bigint: {other:?}"),
            None => break,
        }
    }

    let beside = beside.unwrap_or_default();

    (read, beside.iter().map(|note| note.id).collect())
}

/// However many rows a result has, none is lost, repeated or moved by a
/// statement run beside its cursor after the first read, whether the rest is
/// buffered or fetched in batches.
pub fn rows_around_a_statement_beside_them(exec: &PgExecutor) {
    for count in 0..=5 {
        let tx = exec.begin().expect("begin");

        delete::<Note>()
            .filter(Note::ID.gt(0))
            .affected()
            .execute(&tx)
            .expect("no notes");
        add(&tx, count);

        for batch in [None, Some(TWO)] {
            let (read, beside) = read_around(&tx, batch);

            assert_eq!(read.len(), count, "in batches of {batch:?}");
            assert_eq!(read, beside, "in batches of {batch:?}");
        }

        tx.commit().expect("commit");

        let (read, beside) = read_around(exec, None);

        assert_eq!(read.len(), count, "outside a transaction");
        assert_eq!(read, beside, "outside a transaction");
    }
}
