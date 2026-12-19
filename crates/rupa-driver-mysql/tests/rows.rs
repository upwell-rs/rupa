//! Streamed results on a real MySQL 8 (Docker): the shared `rows_*` cases,
//! the busy contract across threads, what a stream dropped early leaves
//! behind, and the driver's own error a stream fails with.

use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use mysql::prelude::Queryable;
use rupa::core::{ResultError, Row, SqlType, Value};
use rupa::prelude::*;
use rupa::sync::{Executor, Pool, Transaction, Transactional, TxConnection};
use rupa::{DbConfig, TxError};
use rupa_conformance::{MYSQL_DDL, NewNote, Note, SyncHarness, SyncPause};
use rupa_driver_mysql::{MySqlError, MySqlExecutor, MySqlPool};
use testcontainers_modules::mysql::Mysql;
use testcontainers_modules::testcontainers::runners::SyncRunner;

struct My(MySqlExecutor);

impl SyncHarness for My {
    type Exec = MySqlExecutor;

    fn reset(&mut self) {
        self.0.clean().expect("clean");
        self.0.script(MYSQL_DDL).expect("reset schema");
    }

    fn exec(&mut self) -> &mut MySqlExecutor {
        &mut self.0
    }
}

/// The one integer column of a row.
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

const MANY: usize = 100_000;

/// `MANY` rows; the session allows the recursion (see `rows`).
fn many() -> Query<impl Iterator<Item = Count>> {
    raw()
        .sql(
            "WITH RECURSIVE c(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM c WHERE n < 100000) \
             SELECT n FROM c",
        )
        .rows::<Vec<Count>>()
        .streamed()
}

fn every_note() -> Query<impl Iterator<Item = Note>> {
    select::<Note>().order_by(Note::ID.asc()).streamed()
}

fn add(e: &impl Executor, count: usize) {
    for n in 1..=count {
        insert::<Note>()
            .value(&NewNote {
                title: format!("n{n}"),
                pinned: false,
            })
            .affected()
            .execute(e)
            .expect("insert");
    }
}

#[test]
fn rows() {
    let node = Mysql::default().start().expect("start mysql container");
    let url = format!(
        "mysql://root@127.0.0.1:{}/test",
        node.get_host_port_ipv4(3306).expect("port")
    );
    let opts = mysql::Opts::from_url(&url).expect("url");
    // MySQL restarts once during initialization; retry until it accepts.
    let exec = (0..60)
        .find_map(|_| {
            MySqlExecutor::connect(opts.clone())
                .inspect_err(|_| thread::sleep(Duration::from_millis(500)))
                .ok()
        })
        .expect("connect");
    let mut h = My(exec);

    rupa_conformance::run_rows_sync(&mut h);
    rupa_conformance::run_run_time_text_sync(&mut h);

    h.reset();
    another_thread_is_refused_while_a_stream_is_open(&h.0);
    h.reset();
    h.0.script("SET SESSION cte_max_recursion_depth = 1000000")
        .expect("allow the recursion");
    a_large_result_dropped_after_one_row_leaves_the_connection_clean(&h.0);
    h.reset();
    a_failure_mid_stream_is_the_drivers_error(&h.0);
    h.reset();

    let pause = UserLock {
        holder: Mutex::new(mysql::Conn::new(opts).expect("connect the holder")),
        id: h.0.connection().connection_id(),
    };

    rupa_conformance::busy_sync(&h.0, h.0.gate(), &pause, |e| {
        matches!(e, MySqlError::Tx(TxError::Busy))
    });
    let pool = |size| {
        let pool = MySqlPool::connect(&DbConfig::new(&url).max_connections(size)).expect("pool");

        pool.get()
            .expect("checkout")
            .script(MYSQL_DDL)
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

/// A statement MySQL holds at a user lock (`GET_LOCK`) another session,
/// the holder, keeps. `id` is the executor's connection.
struct UserLock {
    holder: Mutex<mysql::Conn>,
    id: u32,
}

impl SyncPause<MySqlExecutor> for UserLock {
    fn hold(&self) {
        self.holder
            .lock()
            .expect("the holder")
            .query_drop("DO GET_LOCK('rupa_busy', 10)")
            .expect("locked");
    }

    fn statement(&self, exec: &MySqlExecutor) {
        raw()
            .sql("SELECT GET_LOCK('rupa_busy', 60), RELEASE_LOCK('rupa_busy')")
            .rows::<Vec<Done>>()
            .execute(exec)
            .expect("locks once released");
    }

    fn wait_until_paused(&self) {
        let mut holder = self.holder.lock().expect("the holder");
        let waits = |holder: &mut mysql::Conn| -> bool {
            holder
                .exec_first::<u64, _, _>(
                    "SELECT count(*) FROM information_schema.processlist \
                     WHERE id = ? AND state = 'User lock'",
                    (self.id,),
                )
                .expect("the processlist reads")
                == Some(1)
        };

        while !waits(&mut holder) {
            thread::yield_now();
        }
    }

    fn release(&self) {
        self.holder
            .lock()
            .expect("the holder")
            .query_drop("DO RELEASE_LOCK('rupa_busy')")
            .expect("unlocked");
    }
}

/// Another thread's statement fails while a stream is open, instead of
/// waiting for the lock the stream holds.
fn another_thread_is_refused_while_a_stream_is_open(exec: &MySqlExecutor) {
    add(exec, 2);

    let mut open = every_note().execute(&exec);

    open.next().expect("a first row").expect("it reads");

    let refused = thread::scope(|s| {
        s.spawn(|| select::<Note>().all().execute(exec))
            .join()
            .expect("the thread ran")
    });

    assert_eq!(
        refused.expect_err("busy").to_string(),
        TxError::Busy.to_string()
    );
    assert_eq!(open.count(), 1, "the stream reads on");
    assert_eq!(select::<Note>().all().execute(exec).expect("free").len(), 2);
}

/// A large result dropped after its first row: the rest is read and
/// discarded before the lock is released, so the next statement's answer is
/// its own, in and out of a transaction.
fn a_large_result_dropped_after_one_row_leaves_the_connection_clean(exec: &MySqlExecutor) {
    {
        let mut open = many().execute(&exec);

        assert_eq!(open.next().expect("a row").expect("it reads"), Count(1));
    }

    assert!(!exec.is_dirty());
    assert!(
        select::<Note>()
            .all()
            .execute(exec)
            .expect("its own answer")
            .is_empty()
    );
    assert_eq!(many().execute(&exec).count(), MANY);

    let tx = exec.begin().expect("begin");

    {
        let mut open = many().execute(&tx);

        assert_eq!(open.next().expect("a row").expect("it reads"), Count(1));
    }

    add(&tx, 1);
    tx.commit().expect("commit after the dropped stream");
    assert_eq!(every_note().execute(&exec).count(), 1);
}

/// Five rows, the third of which MySQL fails to compute (`'{'` is not
/// JSON): the failure happens while the result is sent.
const FAILS_ON_THE_THIRD_ROW: &str = "WITH RECURSIVE c(n) AS \
     (SELECT 1 UNION ALL SELECT n + 1 FROM c WHERE n < 5) \
     SELECT n, JSON_EXTRACT(CASE WHEN n = 3 THEN '{' ELSE '1' END, '$') FROM c";

/// MySQL's own error, as `MySqlError::Db`: its code, if `item` is one.
fn server_code<T>(item: &Result<T, MySqlError>) -> Option<u16> {
    match item {
        Err(MySqlError::Db(mysql::Error::MySqlError(e))) => Some(e.code),
        _ => None,
    }
}

/// A row MySQL fails to compute mid-stream is the stream's last item, as
/// the driver's own error with the code the buffered path returns.
fn a_failure_mid_stream_is_the_drivers_error(exec: &MySqlExecutor) {
    let query = || raw().sql(FAILS_ON_THE_THIRD_ROW).rows::<Vec<Count>>();
    let buffered = query().execute(exec);
    let streamed: Vec<_> = query().streamed().execute(&exec).collect();
    let code = server_code(&buffered).expect("the buffered read fails with MySQL's error");

    assert_eq!(code, 3141, "ER_INVALID_JSON_TEXT_IN_PARAM: {buffered:?}");
    assert_eq!(
        streamed.last().and_then(server_code),
        Some(code),
        "{streamed:?}"
    );
    assert!(
        streamed[..streamed.len() - 1].iter().all(Result::is_ok),
        "only the last item fails: {streamed:?}"
    );
    assert!(!exec.is_dirty(), "the failed result owes nothing");
    assert!(
        select::<Note>()
            .all()
            .execute(exec)
            .expect("its own answer")
            .is_empty()
    );
}
