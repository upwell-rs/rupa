//! The first `FETCH` of a server-side cursor, which opening a batched stream
//! sends with its `DECLARE`: one that fails, and one cancelled in flight.

use std::pin::pin;

use futures_util::StreamExt;
use futures_util::future::{Either, select as either};
use rupa::asynchronous::{Transaction, Transactional, TxConnection};
use rupa::prelude::*;
use rupa_driver_sqlx::postgres::PgExecutor;

use crate::observer::{Observer, open_cursors};
use crate::{PG_FAILS, TWO, database_code};

/// The view `first_row`, whose one row PostgreSQL computes on the first
/// `FETCH`.
#[derive(Debug, Entity)]
#[entity(table = "first_row")]
struct FirstRow {
    #[id]
    n: i64,
}

/// A first `FETCH` that fails is the stream's one item, as PostgreSQL's own
/// error. It aborted the transaction, whose rollback closes the cursor, so
/// no `CLOSE` is sent or owed.
pub(crate) async fn a_failed_first_fetch_owes_no_close(exec: &PgExecutor, observer: &mut Observer) {
    exec.script(
        "CREATE OR REPLACE VIEW first_row AS \
         SELECT (1 / (n - n))::int8 AS n FROM generate_series(1, 3) AS n",
    )
    .await
    .expect("create the view");

    let tx = exec.begin().await.expect("begin");
    let items: Vec<_> = select::<FirstRow>()
        .batches(TWO)
        .execute(&tx)
        .collect()
        .await;
    let last = observer.last_statement().await;

    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(
        database_code(&items[0]).as_deref(),
        Some(PG_FAILS.code),
        "{items:?}"
    );
    assert!(last.starts_with("FETCH 2 FROM \"rupa_"), "{last}");
    assert!(!exec.is_dirty(), "no CLOSE is owed");

    tx.rollback().await.expect("roll back");
    assert_eq!(open_cursors(exec).await, 0);
}

/// A stream dropped while its first `FETCH` waits for a lock the observer
/// holds has declared its cursor: its `CLOSE` is owed, and sent before the
/// transaction's next statement.
pub(crate) async fn a_cancelled_first_fetch_owes_its_close(
    exec: &PgExecutor,
    observer: &mut Observer,
) {
    exec.script(
        "CREATE OR REPLACE VIEW first_row AS \
         SELECT length(pg_advisory_xact_lock(4242)::text)::int8 AS n",
    )
    .await
    .expect("create the view");
    observer.advisory("SELECT pg_advisory_lock(4242)").await;

    let tx = exec.begin().await.expect("begin");

    {
        let mut open = select::<FirstRow>().batches(TWO).execute(&tx);
        let waiting = async {
            while !observer.waits_for_a_lock().await {
                tokio::task::yield_now().await;
            }
        };

        assert!(
            matches!(
                either(pin!(open.next()), pin!(waiting)).await,
                Either::Right(_)
            ),
            "the first FETCH waits"
        );
    }

    assert!(exec.is_dirty(), "the CLOSE is owed");
    observer.advisory("SELECT pg_advisory_unlock(4242)").await;
    assert_eq!(open_cursors(&tx).await, 0, "the next statement closed it");
    assert!(!exec.is_dirty());

    tx.commit().await.expect("commit");
}
