//! Streamed results on a real Postgres: the shared `rows_*` cases, the
//! server-side cursor batches inside a transaction are fetched through,
//! and the driver's own error a stream fails with.

use std::num::NonZeroUsize;

use postgres::error::SqlState;
use rupa::core::{ResultError, Row, SqlType, Value};
use rupa::prelude::*;
use rupa::sync::{Executor, Portal, Transaction, Transactional, TxConnection};
use rupa_conformance::{NewNote, Note, POSTGRES_DDL, SyncHarness};
use rupa_driver_postgres::{PgError, PgExecutor};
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
        let mut open = tx.rows(notes_in_twos());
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

    let batches: Vec<Vec<Note>> = tx
        .rows(notes_in_twos())
        .map(|b| b.expect("reads"))
        .collect();

    assert_eq!(batches.iter().map(Vec::len).collect::<Vec<_>>(), [2, 2, 1]);
    assert_eq!(open_cursors(&tx), 0, "the last batch closed the cursor");

    {
        let mut open = tx.rows(every_note());

        open.next().expect("a first row").expect("it reads");
        assert!(
            last_statement(observer, pid).starts_with("SELECT"),
            "one-row items read the query itself"
        );
    }

    add(&tx, 1);
    tx.commit().expect("the transaction stays usable");

    {
        let mut open = exec.rows(notes_in_twos());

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
        let mut open = exec.rows(many());

        assert_eq!(open.next().expect("a row").expect("it reads"), Count(1));
    }

    assert_eq!(
        open_cursors(exec),
        0,
        "the next statement reads its own answer"
    );
    assert!(!exec.is_dirty());
    assert_eq!(exec.rows(many()).count(), 100_000);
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
/// lazily outside a transaction and from a declared cursor's `FETCH`
/// inside one.
fn a_failure_mid_stream_is_the_drivers_error(exec: &PgExecutor) {
    let query = || raw().sql(DIVIDES_BY_ZERO).rows::<Vec<Count>>();
    let buffered = query().execute(exec);
    let lazy: Vec<_> = exec.rows(query().streamed()).collect();

    assert!(divided_by_zero(&buffered), "{buffered:?}");
    assert!(lazy.last().is_some_and(divided_by_zero), "{lazy:?}");
    assert!(
        lazy[..lazy.len() - 1].iter().all(Result::is_ok),
        "only the last item fails: {lazy:?}"
    );
    assert!(!exec.is_dirty(), "the failed result owes nothing");

    let tx = exec.begin().expect("begin");
    let declared: Vec<_> = tx.rows(query().batches(TWO)).collect();

    assert_eq!(declared.len(), 2, "one batch, then the error: {declared:?}");
    assert!(
        matches!(&declared[0], Ok(batch) if *batch == [Count(0), Count(1)]),
        "the first FETCH reads two rows: {declared:?}"
    );
    assert!(divided_by_zero(&declared[1]), "{declared:?}");
    tx.rollback().expect("roll back the failed transaction");
    assert_eq!(open_cursors(exec), 0);
}
