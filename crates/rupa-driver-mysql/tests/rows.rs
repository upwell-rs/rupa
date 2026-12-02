//! Streamed results on a real MySQL 8 (Docker): the shared `rows_*` cases,
//! the busy contract across threads, and what a stream dropped early leaves
//! behind.

use std::thread;
use std::time::Duration;

use rupa::TxError;
use rupa::core::{ResultError, Row, SqlType, Value};
use rupa::prelude::*;
use rupa::sync::{Executor, Portal, Transaction, Transactional, TxConnection};
use rupa_conformance::{MYSQL_DDL, NewNote, Note, SyncHarness};
use rupa_driver_mysql::MySqlExecutor;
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

    h.reset();
    another_thread_is_refused_while_a_stream_is_open(&h.0);
    h.reset();
    h.0.script("SET SESSION cte_max_recursion_depth = 1000000")
        .expect("allow the recursion");
    a_large_result_dropped_after_one_row_leaves_the_connection_clean(&h.0);
}

/// Another thread's statement fails while a stream is open, instead of
/// waiting for the lock the stream holds.
fn another_thread_is_refused_while_a_stream_is_open(exec: &MySqlExecutor) {
    add(exec, 2);

    let mut open = exec.rows(every_note());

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
        let mut open = exec.rows(many());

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
    assert_eq!(exec.rows(many()).count(), MANY);

    let tx = exec.begin().expect("begin");

    {
        let mut open = tx.rows(many());

        assert_eq!(open.next().expect("a row").expect("it reads"), Count(1));
    }

    add(&tx, 1);
    tx.commit().expect("commit after the dropped stream");
    assert_eq!(exec.rows(every_note()).count(), 1);
}
