//! Streamed results on PostgreSQL through sqlx: the shared `rows_*` cases, the
//! server-side cursor batches inside a transaction are fetched through,
//! whose `CLOSE` a dropped stream leaves owed, the statements that passed
//! their busy check before a stream opened, and the driver's own error a
//! stream fails with from a later `FETCH`.

use std::cell::Cell;
use std::future::poll_fn;
use std::task::Poll;
use std::time::Duration;

use crate::common::PgServer;
use crate::{
    Count, PG_FAILS, PG_MANY, Sqlx, TWO, add, database_code, every_note, is_busy, loads_on_a_pool,
    notes_in_twos, on_pools, on_single, shared,
};
use futures_util::StreamExt;
use rupa::TxError;
use rupa::asynchronous::{Executor, Portal, Transaction, Transactional, TxConnection};
use rupa::core::{ResultError, Row};
use rupa::prelude::*;
use rupa_conformance::{Harness, NewNote, Note, POSTGRES_DDL};
use rupa_driver_sqlx::postgres::PgExecutor;
use rupa_driver_sqlx::sqlx::{Connection as _, PgConnection};
use rupa_driver_sqlx::{SqlxError, sqlx};

#[tokio::test]
async fn rows() {
    let server = PgServer::start().await;
    let url = server.url.as_str();
    let mut h = Sqlx {
        exec: server.connect().await,
        ddl: POSTGRES_DDL,
    };

    on_pools::<sqlx::Postgres>(url, POSTGRES_DDL).await;
    loads_on_a_pool::<sqlx::Postgres>(url, POSTGRES_DDL).await;
    on_single::<sqlx::Postgres>(url, &[POSTGRES_DDL]).await;
    let pid: i32 = sqlx_scalar(h.exec.connection(), "SELECT pg_backend_pid()").await;
    let mut observer = Observer {
        conn: PgConnection::connect(url).await.expect("connect"),
        pid,
    };

    shared(&mut h, PG_MANY, PG_FAILS).await;

    h.reset().await;
    batches_in_a_transaction_use_a_server_cursor(&h.exec, &mut observer).await;
    h.reset().await;
    a_dropped_cursor_is_closed_by_the_next_statement(&h.exec).await;
    h.reset().await;
    a_failed_fetch_is_the_drivers_error(&h.exec, &mut observer).await;
    h.reset().await;
    tokio::time::timeout(
        Duration::from_secs(30),
        a_stream_waits_for_the_statements_that_passed_their_check(&h.exec, &mut observer),
    )
    .await
    .expect("nothing deadlocks");
}

/// A row whose columns are not read.
struct Done;

impl FromRow for Done {
    fn from_row(_: &dyn Row) -> Result<Self, ResultError> {
        Ok(Done)
    }
}

/// Resolves once `condition` holds, polling it each time the task is.
async fn until(condition: impl Fn() -> bool) {
    poll_fn(|cx| {
        if condition() {
            return Poll::Ready(());
        }

        cx.waker().wake_by_ref();

        Poll::Pending
    })
    .await;
}

/// The busy contract across futures, on one task: the async counterpart
/// of `rupa_conformance::busy_sync`.
///
/// 1. A statement, P, waits inside PostgreSQL for an advisory lock the
///    observer holds, with the connection locked.
/// 2. An insert, W, passes its busy check and waits for the connection.
/// 3. A stream opens: it waits for P and W, without the connection.
/// 4. A statement started now fails at once, though P still runs.
/// 5. Released, P and W finish, then the stream reads, W's note included.
///    Holding the stream, its future waits for W's answer (had W waited
///    for the stream, this would deadlock), and a later statement fails.
///
/// Two notes are inserted first, so the stream is still open after its
/// first row. One task polls them all, so W's count and check happen in
/// one poll: unlike on threads, W always passes its check before the
/// stream enters.
async fn a_stream_waits_for_the_statements_that_passed_their_check(
    exec: &PgExecutor,
    observer: &mut Observer,
) {
    add(exec, 2).await;

    let before = select::<Note>()
        .all()
        .execute(exec)
        .await
        .expect("counted")
        .len();
    let gate = exec.gate();
    let paused = Cell::new(false);
    let answer = Cell::new(None);

    observer.advisory("SELECT pg_advisory_lock(4242)").await;

    let statement = async {
        raw()
            .sql("SELECT pg_advisory_xact_lock(4242)")
            .rows::<Vec<Done>>()
            .execute(exec)
            .await
            .expect("locks once released");
    };
    let writer = async {
        let note = NewNote {
            title: "waiting".into(),
            pinned: false,
        };

        until(|| paused.get()).await;
        answer.set(Some(
            insert::<Note>().value(&note).affected().execute(exec).await,
        ));
    };
    let reader = async {
        until(|| gate.running() == 2).await;

        let mut open = every_note().execute(&exec);
        let first = open.next().await;

        let waited_for = poll_fn(|cx| match answer.take() {
            Some(answered) => Poll::Ready(answered),
            None => {
                cx.waker().wake_by_ref();

                Poll::Pending
            }
        })
        .await;
        let later = select::<Note>().all().execute(exec).await.map(drop);
        let read = usize::from(first.is_some_and(|note| note.is_ok())) + open.count().await;

        (waited_for, later, read)
    };
    let control = async {
        while !observer.waits_for_a_lock().await {
            tokio::task::yield_now().await;
        }

        paused.set(true);
        until(|| gate.is_reading()).await;

        let refused = select::<Note>().all().execute(exec).await.map(drop);

        observer.advisory("SELECT pg_advisory_unlock(4242)").await;

        refused
    };
    let ((), (), (waited_for, later, read), refused) =
        futures_util::future::join4(statement, writer, reader, control).await;

    assert!(
        matches!(refused, Err(SqlxError::Tx(TxError::Busy))),
        "a statement after the stream entered fails at once: {refused:?}"
    );
    assert!(
        matches!(later, Err(SqlxError::Tx(TxError::Busy))),
        "a statement while the stream is open fails at once: {later:?}"
    );
    assert!(
        matches!(waited_for, Ok(1)),
        "the statement that passed its check ran: {waited_for:?}"
    );
    assert_eq!(
        read,
        before + 1,
        "the stream read after the statement finished"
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

/// A `select` read in batches inside a transaction comes from a declared
/// cursor; a later `FETCH` that fails is the stream's last item, as
/// PostgreSQL's own error (`SqlxError::Db`, SQLSTATE `22012`), after the
/// batch fetched before it. The rollback closes the cursor.
///
/// Raw SQL is no `select` and declares no cursor, so the query is the
/// DSL's, over a view that fails on its fourth row.
async fn a_failed_fetch_is_the_drivers_error(exec: &PgExecutor, observer: &mut Observer) {
    exec.script(QUOTIENTS).await.expect("create the view");

    let tx = exec.begin().await.expect("begin");
    let mut open = select::<Quotient>().batches(TWO).execute(&tx);
    let first = open.next().await.expect("a first batch");
    let first_from = observer.last_statement().await;
    let failed = open.next().await.expect("the error is an item");
    let failed_in = observer.last_statement().await;
    let after = open.next().await;

    assert!(
        matches!(&first, Ok(batch) if *batch == [Quotient { n: 0, x: 0 }, Quotient { n: 1, x: 0 }]),
        "{first:?}"
    );
    assert!(
        first_from.starts_with("FETCH 2 FROM \"rupa_"),
        "the first batch is fetched from a declared cursor: {first_from}"
    );
    assert_eq!(
        database_code(&failed).as_deref(),
        Some(PG_FAILS.code),
        "{failed:?}"
    );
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

/// The cursors rupa declared on `e`'s session.
async fn open_cursors(e: &impl Executor) -> i64 {
    let counts = raw()
        .sql("SELECT count(*)::int8 FROM pg_cursors WHERE name LIKE 'rupa\\_%'")
        .rows::<Vec<Count>>()
        .execute(e)
        .await
        .expect("counted");

    counts[0].0
}

async fn sqlx_scalar(conn: &mut PgConnection, sql: &'static str) -> i32 {
    rupa_driver_sqlx::sqlx::query_scalar(sql)
        .fetch_one(conn)
        .await
        .expect("a scalar")
}

/// Another session, watching the session `pid`.
struct Observer {
    conn: PgConnection,
    pid: i32,
}

impl Observer {
    /// The statement the watched session ran last.
    async fn last_statement(&mut self) -> String {
        rupa_driver_sqlx::sqlx::query_scalar("SELECT query FROM pg_stat_activity WHERE pid = $1")
            .bind(self.pid)
            .fetch_one(&mut self.conn)
            .await
            .expect("the session is listed")
    }

    /// Whether the watched session waits for a lock.
    async fn waits_for_a_lock(&mut self) -> bool {
        rupa_driver_sqlx::sqlx::query_scalar(
            "SELECT wait_event_type IS NOT DISTINCT FROM 'Lock' FROM pg_stat_activity WHERE pid = $1",
        )
        .bind(self.pid)
        .fetch_one(&mut self.conn)
        .await
        .expect("the session is listed")
    }

    /// Takes or releases an advisory lock on the observer's own session.
    async fn advisory(&mut self, sql: &'static str) {
        rupa_driver_sqlx::sqlx::query(sql)
            .execute(&mut self.conn)
            .await
            .expect("the advisory lock statement runs");
    }
}

/// Inside a transaction, batches come from `FETCH` on a declared cursor;
/// one-row items, and batches outside a transaction, are read lazily from
/// the query itself.
async fn batches_in_a_transaction_use_a_server_cursor(exec: &PgExecutor, observer: &mut Observer) {
    add(exec, 5).await;

    let tx = exec.begin().await.expect("begin");

    {
        let mut open = notes_in_twos().execute(&tx);
        let first = open.next().await.expect("a first batch").expect("it reads");

        assert_eq!(first.len(), 2);
        assert!(
            observer
                .last_statement()
                .await
                .starts_with("FETCH 2 FROM \"rupa_"),
            "a batch is fetched from a cursor"
        );
        assert!(
            is_busy(select::<Note>().all().execute(&tx).await),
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
            observer.last_statement().await.starts_with("SELECT"),
            "one-row items read the query itself"
        );
    }

    assert!(!exec.is_dirty(), "a lazy result owes nothing");
    tx.commit().await.expect("commit");

    {
        let mut open = notes_in_twos().execute(&exec);

        open.next().await.expect("a first batch").expect("it reads");
        assert!(
            observer.last_statement().await.starts_with("SELECT"),
            "outside a transaction, batches are grouped on the client"
        );
    }
}

/// A batched stream dropped before its end owes its cursor's `CLOSE`: the
/// next statement sends it first, a savepoint's release too, and a commit
/// or rollback makes it unnecessary.
async fn a_dropped_cursor_is_closed_by_the_next_statement(exec: &PgExecutor) {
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
    exec.clean().await.expect("clean sends the CLOSE");
    assert!(!exec.is_dirty());
    assert_eq!(open_cursors(&tx).await, 0);

    drop_after_one_batch(&tx).await;
    drop(tx);
    assert!(exec.is_dirty(), "the rollback is owed");
    assert_eq!(
        open_cursors(exec).await,
        0,
        "the rollback closed the cursor"
    );
    assert!(!exec.is_dirty());
    assert!(
        exec.script("SAVEPOINT probe").await.is_err(),
        "no transaction is left open"
    );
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
