//! The first row or batch, which a cursor reads as it opens: a query that
//! fails on it, and a stream dropped while the server computes it.

use std::pin::pin;

use futures_util::StreamExt;
use futures_util::future::{Either, select as either};
use rupa::asynchronous::{Transaction, Transactional, TxConnection};
use rupa::prelude::*;
use rupa_driver_tokio_postgres::PgExecutor;

use crate::cursor::{Observer, last_statement, open_cursors};
use crate::{TWO, divided_by_zero};

/// Views of one row: the `share` of the first divides by a column that is 0,
/// and `held` of the second waits for an advisory lock.
const VIEWS: &str = "CREATE TABLE divisors (id bigint PRIMARY KEY, by bigint NOT NULL); \
     INSERT INTO divisors VALUES (1, 0); \
     CREATE VIEW shares AS SELECT id, 1 / by AS share FROM divisors; \
     CREATE VIEW guarded AS \
     SELECT id, pg_advisory_xact_lock_shared(4343)::text AS held FROM divisors";

/// A row of the `shares` view.
#[derive(Debug, Entity)]
#[entity(table = "shares")]
struct Share {
    #[id]
    id: i64,
    share: i64,
}

/// A row of the `guarded` view.
#[derive(Debug, Entity)]
#[entity(table = "guarded")]
struct Guarded {
    #[id]
    id: i64,
    held: String,
}

/// A query the server fails to run for its first row yields the error once.
/// Its prepared statement is not kept. The server closes a declared cursor
/// itself, so no `CLOSE` follows the failed `FETCH` or is owed.
pub async fn a_query_that_fails_on_its_first_row_fails_once(
    exec: &PgExecutor,
    observer: &Observer,
) {
    let query = || select::<Share>().order_by(Share::ID.asc());

    observer
        .client
        .batch_execute(VIEWS)
        .await
        .expect("create the views");
    exec.statement_cache().clear();

    let rows: Vec<_> = query().streamed().execute(&exec).collect().await;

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

    let tx = exec.begin().await.expect("begin");
    let batches: Vec<_> = query().batches(TWO).execute(&tx).collect().await;
    let last = last_statement(observer).await;

    assert!(
        matches!(&batches[..], [batch] if divided_by_zero(batch)),
        "{batches:?}"
    );
    assert!(last.starts_with("FETCH 2 FROM \"rupa_"), "{last}");
    assert!(!exec.is_dirty(), "no CLOSE is owed");
    assert_eq!(
        exec.statement_cache().len(),
        0,
        "a failed statement is kept"
    );
    tx.rollback()
        .await
        .expect("roll back the failed transaction");
    assert_eq!(open_cursors(exec).await, 0);
}

/// Waits until the watched session's `FETCH` waits for a lock.
async fn fetch_waits(observer: &Observer) {
    let Observer { client, pid } = observer;
    let waits = async || -> bool {
        client
            .query_one(
                "SELECT query LIKE 'FETCH%' AND wait_event_type IS NOT DISTINCT FROM 'Lock' \
                 FROM pg_stat_activity WHERE pid = $1",
                &[pid],
            )
            .await
            .expect("the session is listed")
            .get(0)
    };

    while !waits().await {}
}

/// A stream dropped while the server runs its first `FETCH` owes the
/// `CLOSE` of the cursor it declared, which the next statement sends.
pub async fn a_stream_dropped_while_its_first_batch_runs(exec: &PgExecutor, observer: &Observer) {
    observer
        .client
        .batch_execute("SELECT pg_advisory_lock(4343)")
        .await
        .expect("locked");

    let tx = exec.begin().await.expect("begin");

    {
        let mut open = select::<Guarded>().batches(TWO).execute(&tx);
        let waits = pin!(fetch_waits(observer));
        let first = either(open.next(), waits).await;

        assert!(matches!(first, Either::Right(_)), "the FETCH is held");
    }

    assert!(exec.is_dirty(), "the CLOSE is owed");
    observer
        .client
        .batch_execute("SELECT pg_advisory_unlock(4343)")
        .await
        .expect("unlocked");
    assert_eq!(
        open_cursors(&tx).await,
        0,
        "the next statement closed it first"
    );
    assert!(!exec.is_dirty());
    tx.commit().await.expect("the transaction stays usable");
}
