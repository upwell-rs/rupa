//! Streamed results on a real Postgres: the shared `rows_*` cases, the
//! server-side cursor batches inside a transaction are fetched through,
//! the driver's own error a stream fails with, from the query itself or
//! from a later `FETCH`, and the busy contract across threads.

use std::num::NonZeroUsize;
use std::sync::Mutex;
use std::thread;

use postgres::error::SqlState;
use rupa::core::{ResultError, Row, SqlType, Value};
use rupa::prelude::*;
use rupa::sync::{Executor, Pool, Transaction, Transactional, TxConnection};
use rupa::{DbConfig, TxError};
use rupa_conformance::{NewNote, Note, POSTGRES_DDL, SyncHarness, SyncPause};
use rupa_driver_postgres::{PgError, PgExecutor, PgPool};
use testcontainers_modules::postgres::Postgres;
use testcontainers_modules::testcontainers::runners::SyncRunner;

const TWO: NonZeroUsize = NonZeroUsize::new(2).expect("two is not zero");

struct Pg(PgExecutor);

impl SyncHarness for Pg {
    type Exec = PgExecutor;

    fn reset(&mut self) {
        self.0.clean().expect("clean");
        self.0
            .client()
            .batch_execute(POSTGRES_DDL)
            .expect("reset schema");
    }

    fn exec(&mut self) -> &mut PgExecutor {
        &mut self.0
    }
}

/// The one `int8` column of a row.
#[derive(Debug, PartialEq)]
struct Count(i64);

impl FromRow for Count {
    fn from_row(row: &dyn Row) -> Result<Self, ResultError> {
        match row.get(0, SqlType::I64)? {
            Value::I64(n) => Ok(Count(n)),
            _ => Err(ResultError::ShapeMismatch),
        }
    }
}

fn notes_in_twos() -> Query<impl Iterator<Item = Vec<Note>>> {
    select::<Note>().order_by(Note::ID.asc()).batches(TWO)
}

fn every_note() -> Query<impl Iterator<Item = Note>> {
    select::<Note>().order_by(Note::ID.asc()).streamed()
}

fn add(e: &impl Executor, count: usize) {
    for n in 1..=count {
        let note = NewNote {
            title: format!("n{n}"),
            pinned: false,
        };

        insert::<Note>()
            .value(&note)
            .affected()
            .execute(e)
            .expect("insert");
    }
}

/// The cursors open on `e`'s session.
fn open_cursors(e: &impl Executor) -> i64 {
    let counts = raw()
        .sql("SELECT count(*)::int8 FROM pg_cursors WHERE name LIKE 'rupa\\_%'")
        .rows::<Vec<Count>>()
        .execute(e)
        .expect("counted");

    counts[0].0
}

/// The statement the session `pid` ran last, as another session sees it.
fn last_statement(observer: &mut postgres::Client, pid: i32) -> String {
    observer
        .query_one("SELECT query FROM pg_stat_activity WHERE pid = $1", &[&pid])
        .expect("the session is listed")
        .get(0)
}

#[test]
fn rows() {
    let node = Postgres::default()
        .start()
        .expect("start postgres container");
    let url = format!(
        "postgres://postgres:postgres@{}:{}/postgres",
        node.get_host().expect("host"),
        node.get_host_port_ipv4(5432).expect("port")
    );
    let client = postgres::Client::connect(&url, postgres::NoTls).expect("connect");
    let mut observer = postgres::Client::connect(&url, postgres::NoTls).expect("connect");
    let mut h = Pg(PgExecutor::new(client));

    rupa_conformance::run_rows_sync(&mut h);
    rupa_conformance::run_run_time_text_sync(&mut h);

    h.reset();

    let pid: i32 =
        h.0.client()
            .query_one("SELECT pg_backend_pid()", &[])
            .expect("pid")
            .get(0);

    batches_in_a_transaction_use_a_server_cursor(&h.0, &mut observer, pid);
    h.reset();
    a_lazy_result_dropped_early_leaves_the_connection_clean(&h.0);
    h.reset();
    a_failure_mid_stream_is_the_drivers_error(&h.0);
    a_failed_fetch_is_the_drivers_error(&h.0, &mut observer, pid);
    h.reset();

    let pause = Advisory {
        holder: Mutex::new(&mut observer),
        pid,
    };

    rupa_conformance::busy_sync(&h.0, h.0.gate(), &pause, |e| {
        matches!(e, PgError::Tx(TxError::Busy))
    });
    let pool = |size| {
        let pool = PgPool::connect(&DbConfig::new(&url).max_connections(size)).expect("pool");

        pool.get()
            .expect("checkout")
            .client()
            .batch_execute(POSTGRES_DDL)
            .expect("reset schema");

        pool
    };

    rupa_conformance::run_pool_rows_sync(pool);
    pollster::block_on(rupa_conformance::loads_on_one_checkout(
        rupa_conformance::Blocking(pool(2)),
    ));
}

/// A row whose columns are not read.
struct Done;

impl FromRow for Done {
    fn from_row(_: &dyn Row) -> Result<Self, ResultError> {
        Ok(Done)
    }
}

/// A statement PostgreSQL holds at an advisory lock another session, the
/// holder, keeps. `pid` is the executor's session.
struct Advisory<'o> {
    holder: Mutex<&'o mut postgres::Client>,
    pid: i32,
}

impl SyncPause<PgExecutor> for Advisory<'_> {
    fn hold(&self) {
        self.holder
            .lock()
            .expect("the holder")
            .batch_execute("SELECT pg_advisory_lock(4242)")
            .expect("locked");
    }

    fn statement(&self, exec: &PgExecutor) {
        raw()
            .sql("SELECT pg_advisory_xact_lock(4242)")
            .rows::<Vec<Done>>()
            .execute(exec)
            .expect("locks once released");
    }

    fn wait_until_paused(&self) {
        let mut holder = self.holder.lock().expect("the holder");
        let waits = |holder: &mut postgres::Client| -> bool {
            holder
                .query_one(
                    "SELECT wait_event_type IS NOT DISTINCT FROM 'Lock' \
                     FROM pg_stat_activity WHERE pid = $1",
                    &[&self.pid],
                )
                .expect("the session is listed")
                .get(0)
        };

        while !waits(&mut holder) {
            thread::yield_now();
        }
    }

    fn release(&self) {
        self.holder
            .lock()
            .expect("the holder")
            .batch_execute("SELECT pg_advisory_unlock(4242)")
            .expect("unlocked");
    }
}

/// Inside a transaction, batches come from `FETCH` on a declared cursor,
/// which is closed when the stream ends or is dropped; one-row items, and
/// batches outside a transaction, are read lazily from the query itself.
fn batches_in_a_transaction_use_a_server_cursor(
    exec: &PgExecutor,
    observer: &mut postgres::Client,
    pid: i32,
) {
    add(exec, 5);

    let tx = exec.begin().expect("begin");

    {
        let mut open = notes_in_twos().execute(&tx);
        let first = open.next().expect("a first batch").expect("it reads");

        assert_eq!(first.len(), 2);
        assert!(
            last_statement(observer, pid).starts_with("FETCH 2 FROM \"rupa_"),
            "a batch is fetched from a cursor"
        );
        assert!(
            select::<Note>().all().execute(&tx).is_err(),
            "busy while the cursor is open"
        );
    }

    assert_eq!(
        open_cursors(&tx),
        0,
        "dropping the stream closed its cursor"
    );

    let batches: Vec<Vec<Note>> = notes_in_twos()
        .execute(&tx)
        .map(|b| b.expect("reads"))
        .collect();

    assert_eq!(batches.iter().map(Vec::len).collect::<Vec<_>>(), [2, 2, 1]);
    assert_eq!(open_cursors(&tx), 0, "the last batch closed the cursor");

    {
        let mut open = every_note().execute(&tx);

        open.next().expect("a first row").expect("it reads");
        assert!(
            last_statement(observer, pid).starts_with("SELECT"),
            "one-row items read the query itself"
        );
    }

    add(&tx, 1);
    tx.commit().expect("the transaction stays usable");

    {
        let mut open = notes_in_twos().execute(&exec);

        open.next().expect("a first batch").expect("it reads");
        assert!(
            last_statement(observer, pid).starts_with("SELECT"),
            "outside a transaction, batches are grouped on the client"
        );
    }

    assert_eq!(open_cursors(exec), 0);
}

/// A lazy result dropped long before its end: the next statement's answer
/// is its own, not a leftover row.
fn a_lazy_result_dropped_early_leaves_the_connection_clean(exec: &PgExecutor) {
    let many = || {
        raw()
            .sql("SELECT generate_series(1, 100000)::int8")
            .rows::<Vec<Count>>()
            .streamed()
    };

    {
        let mut open = many().execute(&exec);

        assert_eq!(open.next().expect("a row").expect("it reads"), Count(1));
    }

    assert_eq!(
        open_cursors(exec),
        0,
        "the next statement reads its own answer"
    );
    assert!(!exec.is_dirty());
    assert_eq!(many().execute(&exec).count(), 100_000);
}

/// Five rows, the third of which divides by zero: Postgres fails while it
/// produces the result, after the rows before it.
const DIVIDES_BY_ZERO: &str = "SELECT (1 / (3 - x))::int8 FROM generate_series(1, 5) x";

/// Whether `item` is Postgres's division-by-zero error, as the driver's own
/// `PgError::Db`.
fn divided_by_zero<T>(item: &Result<T, PgError>) -> bool {
    matches!(
        item,
        Err(PgError::Db(e)) if e.code() == Some(&SqlState::DIVISION_BY_ZERO)
    )
}

/// A failure mid-stream is the stream's last item, as the error the
/// buffered path returns: `PgError::Db` with the server's SQLSTATE, read
/// lazily outside a transaction and inside one. Raw SQL is no `select`, so
/// it declares no cursor: its batches are grouped on the client (a failed
/// `FETCH` is [`a_failed_fetch_is_the_drivers_error`]).
fn a_failure_mid_stream_is_the_drivers_error(exec: &PgExecutor) {
    let query = || raw().sql(DIVIDES_BY_ZERO).rows::<Vec<Count>>();
    let buffered = query().execute(exec);
    let lazy: Vec<_> = query().streamed().execute(&exec).collect();

    assert!(divided_by_zero(&buffered), "{buffered:?}");
    assert!(lazy.last().is_some_and(divided_by_zero), "{lazy:?}");
    assert!(
        lazy[..lazy.len() - 1].iter().all(Result::is_ok),
        "only the last item fails: {lazy:?}"
    );
    assert!(!exec.is_dirty(), "the failed result owes nothing");

    let tx = exec.begin().expect("begin");
    let declared: Vec<_> = query().batches(TWO).execute(&tx).collect();

    assert_eq!(declared.len(), 2, "one batch, then the error: {declared:?}");
    assert!(
        matches!(&declared[0], Ok(batch) if *batch == [Count(0), Count(1)]),
        "the rows before the failure form the first batch: {declared:?}"
    );
    assert!(divided_by_zero(&declared[1]), "{declared:?}");
    tx.rollback().expect("roll back the failed transaction");
    assert_eq!(open_cursors(exec), 0, "no cursor was declared");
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
/// `PgError::Db` with the server's SQLSTATE, after the batch fetched before
/// it. The rollback closes the cursor.
fn a_failed_fetch_is_the_drivers_error(
    exec: &PgExecutor,
    observer: &mut postgres::Client,
    pid: i32,
) {
    observer.batch_execute(QUOTIENTS).expect("create the view");

    let tx = exec.begin().expect("begin");
    let mut open = select::<Quotient>().batches(TWO).execute(&tx);
    let first = open.next().expect("a first batch");
    let first_from = last_statement(observer, pid);
    let failed = open.next().expect("the error is an item");
    let failed_in = last_statement(observer, pid);
    let after = open.next();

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
    tx.rollback().expect("roll back the failed transaction");
    assert_eq!(open_cursors(exec), 0, "the rollback closed the cursor");
}
