//! The server-side cursors batches inside a transaction are fetched through,
//! whose `CLOSE` a dropped stream leaves owed, and the driver's own error a
//! stream fails with from a later `FETCH`.

use futures_util::StreamExt;
use rupa::asynchronous::{Executor, Portal, Transaction, Transactional, TxConnection};
use rupa::prelude::*;
use rupa_conformance::Note;
use rupa_driver_tokio_postgres::PgExecutor;

use crate::common::Count;
use crate::{TWO, add, divided_by_zero, every_note, notes_in_twos};

/// The cursors rupa declared on `e`'s session.
pub async fn open_cursors(e: &impl Executor) -> i64 {
    let counts = raw()
        .sql("SELECT count(*)::int8 FROM pg_cursors WHERE name LIKE 'rupa\\_%'")
        .rows::<Vec<Count>>()
        .execute(e)
        .await
        .expect("counted");

    counts[0].0
}

/// Another session, watching the session `pid`.
pub struct Observer {
    pub client: tokio_postgres::Client,
    pub pid: i32,
}

/// The statement the watched session ran last.
pub async fn last_statement(observer: &Observer) -> String {
    let Observer { client, pid } = observer;

    client
        .query_one("SELECT query FROM pg_stat_activity WHERE pid = $1", &[pid])
        .await
        .expect("the session is listed")
        .get(0)
}

/// Inside a transaction, batches come from `FETCH` on a declared cursor;
/// one-row items, and batches outside a transaction, are read lazily from
/// the query itself.
pub async fn batches_in_a_transaction_use_a_server_cursor(exec: &PgExecutor, observer: &Observer) {
    add(exec, 5).await;

    let tx = exec.begin().await.expect("begin");

    {
        let mut open = notes_in_twos().execute(&tx);
        let first = open.next().await.expect("a first batch").expect("it reads");

        assert_eq!(first.len(), 2);
        assert!(
            last_statement(observer)
                .await
                .starts_with("FETCH 2 FROM \"rupa_"),
            "a batch is fetched from a cursor"
        );
        assert!(
            select::<Note>().all().execute(&tx).await.is_err(),
            "busy while the cursor is open"
        );
    }

    assert_eq!(open_cursors(&tx).await, 0, "closed before the count");

    let batches: Vec<_> = notes_in_twos().execute(&tx).collect().await;

    assert_eq!(batches.len(), 3);
    assert!(!exec.is_dirty(), "the last batch closed the cursor");
    assert_eq!(open_cursors(&tx).await, 0);

    {
        let mut open = every_note().execute(&tx);

        open.next().await.expect("a first row").expect("it reads");
        assert!(
            last_statement(observer).await.starts_with("SELECT"),
            "one-row items read the query itself"
        );
    }

    assert!(!exec.is_dirty(), "a lazy result owes nothing");
    tx.commit().await.expect("commit");

    {
        let mut open = notes_in_twos().execute(&exec);

        open.next().await.expect("a first batch").expect("it reads");
        assert!(
            last_statement(observer).await.starts_with("SELECT"),
            "outside a transaction, batches are grouped on the client"
        );
    }
}

/// A batched stream dropped before its end owes its cursor's `CLOSE`: the
/// next statement sends it first, a savepoint's release too, and a commit
/// or rollback makes it unnecessary.
pub async fn a_dropped_cursor_is_closed_by_the_next_statement(exec: &PgExecutor) {
    async fn drop_after_one_batch(e: &impl Portal) {
        let mut open = notes_in_twos().execute(&e);

        open.next().await.expect("a first batch").expect("it reads");
    }

    add(exec, 5).await;

    let tx = exec.begin().await.expect("begin");

    drop_after_one_batch(&tx).await;
    assert!(exec.is_dirty(), "the CLOSE is owed");
    assert_eq!(
        open_cursors(&tx).await,
        0,
        "the next statement closed it first"
    );
    assert!(!exec.is_dirty());

    let savepoint = tx.begin().await.expect("savepoint");

    drop_after_one_batch(&savepoint).await;
    savepoint.commit().await.expect("released after the CLOSE");
    assert!(!exec.is_dirty());
    assert_eq!(open_cursors(&tx).await, 0);

    drop_after_one_batch(&tx).await;
    tx.commit().await.expect("the commit closes the cursor");
    assert!(!exec.is_dirty());

    let tx = exec.begin().await.expect("begin");

    drop_after_one_batch(&tx).await;
    drop(tx);
    assert!(exec.is_dirty(), "the rollback is owed");
    assert_eq!(
        open_cursors(exec).await,
        0,
        "the rollback closed the cursor"
    );
    assert!(!exec.is_dirty());

    let outside = exec.client().batch_execute("SAVEPOINT probe").await;

    assert!(outside.is_err(), "no transaction is left open");
    assert_eq!(
        select::<Note>()
            .all()
            .execute(exec)
            .await
            .expect("reads")
            .len(),
        5
    );
}

/// A `select` read in batches inside a transaction comes from a declared
/// cursor; a later `FETCH` that fails is the stream's last item, as
/// `PgError::Db` with the server's SQLSTATE, after the batch fetched before
/// it. The rollback closes the cursor.
pub async fn a_failed_fetch_is_the_drivers_error(exec: &PgExecutor, observer: &Observer) {
    exec.client()
        .batch_execute(QUOTIENTS)
        .await
        .expect("create the view");

    let tx = exec.begin().await.expect("begin");
    let mut open = select::<Quotient>().batches(TWO).execute(&tx);
    let first = open.next().await.expect("a first batch");
    let first_from = last_statement(observer).await;
    let failed = open.next().await.expect("the error is an item");
    let failed_in = last_statement(observer).await;
    let after = open.next().await;

    assert!(
        matches!(&first, Ok(batch) if *batch == [Quotient { n: 0, x: 0 }, Quotient { n: 1, x: 0 }]),
        "{first:?}"
    );
    assert!(
        first_from.starts_with("FETCH 2 FROM \"rupa_"),
        "the first batch is fetched from a declared cursor: {first_from}"
    );
    assert!(divided_by_zero(&failed), "{failed:?}");
    assert!(
        failed_in.starts_with("FETCH 2 FROM \"rupa_"),
        "the next FETCH fails: {failed_in}"
    );
    assert!(after.is_none(), "the error is the last item");

    drop(open);
    tx.rollback()
        .await
        .expect("roll back the failed transaction");
    assert_eq!(
        open_cursors(exec).await,
        0,
        "the rollback closed the cursor"
    );
}

/// A view whose `x` divides by zero on the row `n = 3`, its fourth: read
/// two rows at a time, the first `FETCH` succeeds and the second fails.
const QUOTIENTS: &str = "CREATE OR REPLACE VIEW quotients AS \
     SELECT n::int8 AS n, (1 / (3 - n))::int8 AS x FROM generate_series(0, 5) AS n";

/// A row of the `quotients` view.
#[derive(Debug, PartialEq, Entity)]
#[entity(table = "quotients")]
struct Quotient {
    #[id]
    n: i64,
    x: i64,
}
