//! The conformance suite against a real MySQL 8 (Docker): on one executor,
//! then through the registry's pooled `Database`.

mod common;

use std::time::Duration;

use common::Server;
use rupa::asynchronous::Blocking;
use rupa::prelude::*;
use rupa::sync::{Connect as _, Transactional, TxConnection};
use rupa::{DbConfig, DialectId, MySqlOptions, Registry};
use rupa_conformance::scripts::{MYSQL_SCRIPT, REFUSED_MYSQL_SCRIPTS, check_script};
use rupa_conformance::{Harness, MYSQL_DDL, NewNote, Note};
use rupa_driver_mysql::{MySqlDriver, MySqlError, MySqlExecutor, MySqlPool};

/// MySQL aborted the statement as a deadlock victim (`ER_LOCK_DEADLOCK`).
const ER_LOCK_DEADLOCK: u16 = 1213;

struct My(Blocking<MySqlExecutor>);

impl Harness for My {
    type Exec = Blocking<MySqlExecutor>;

    async fn reset(&mut self) {
        self.0.0.clean().expect("clean");
        self.0.0.script(MYSQL_DDL).expect("reset schema");
    }

    fn exec(&mut self) -> &mut Blocking<MySqlExecutor> {
        &mut self.0
    }
}

#[test]
fn conformance() {
    let server = Server::start();
    let url = server.url.as_str();
    let opts = &server.opts;
    let exec = server.connect();
    let mut h = My(Blocking(exec));
    pollster::block_on(rupa_conformance::run(&mut h));
    pollster::block_on(rupa_conformance::run_transactions(&mut h));

    scripts_split_like_the_mysql_client(&h.0);
    a_script_follows_an_owed_rollback(&h.0.0);

    let other = Blocking(MySqlExecutor::connect(opts.clone()).expect("connect"));
    pollster::block_on(rupa_conformance::run_locks(&h.0, &other));
    pollster::block_on(h.reset());
    pollster::block_on(rupa_conformance::loads_read_one_snapshot(&h.0, &other));
    h.0.0
        .script("SET SESSION TRANSACTION ISOLATION LEVEL READ COMMITTED")
        .expect("read committed");
    pollster::block_on(h.reset());
    pollster::block_on(rupa_conformance::loads_read_one_snapshot(&h.0, &other));
    h.0.0
        .script("SET SESSION TRANSACTION ISOLATION LEVEL REPEATABLE READ")
        .expect("repeatable read");
    rupa_conformance::lock_waits_sync(&h.0.0, &other.0);
    pollster::block_on(h.reset());
    rupa_conformance::concurrent_read_then_write_sync(&h.0.0, &other.0);

    h.0.0.script(MYSQL_DDL).expect("reset schema");
    let writers: Vec<_> = (0..4)
        .map(|_| MySqlExecutor::connect(opts.clone()).expect("connect a writer"))
        .collect();
    rupa_conformance::run_concurrent_upserts(
        &writers,
        50,
        |e| matches!(e, MySqlError::Db(mysql::Error::MySqlError(e)) if e.code == ER_LOCK_DEADLOCK),
    );

    observed(&server, &mut h);

    let config = DbConfig::new(url).max_connections(3).driver(
        MySqlOptions::default()
            .statement_cache_size(Some(64))
            .init(vec!["SET time_zone = '+00:00'".into()]),
    );
    let db = pollster::block_on(Registry::new().with(MySqlDriver).connect(&config)).expect("pool");
    pollster::block_on(rupa_conformance::run_database(&db, MYSQL_DDL));
}

/// What the executor and its pool report, also of connecting, and of
/// migrations run on a database of their own.
fn observed(server: &Server, h: &mut My) {
    pollster::block_on(h.reset());
    let slow = server
        .connect()
        .with_slow_statement(Duration::from_nanos(1));
    rupa_conformance::run_observed_sync(&h.0.0, &slow);
    rupa_conformance::run_observed_script_sync(&h.0.0, |sql| h.0.0.script(sql));

    h.0.0
        .script("CREATE DATABASE observed_migration")
        .expect("create a database");
    let url = server.url.replace("/test", "/observed_migration");
    rupa_conformance::run_observed_migration_sync(|| {
        MySqlExecutor::connect(mysql::Opts::from_url(&url).expect("url")).expect("connect")
    });
    rupa_conformance::run_observed_connection_sync(DialectId::MySql, &server.url, |url| {
        MySqlExecutor::connect(mysql::Opts::from_url(&url).expect("url"))
    });
    rupa_conformance::run_observed_connection_sync(DialectId::MySql, &server.url, |url| {
        MySqlPool::connect_one(&DbConfig::new(url))
    });
    rupa_conformance::run_observed_checkout_sync(
        &MySqlPool::connect(&rupa_conformance::impatient_pool_of_one(&server.url)).expect("pool"),
    );
}

/// A transaction dropped while a stream holds the connection owes its
/// rollback: the script sent next runs after it, so only the script's row
/// stays.
fn a_script_follows_an_owed_rollback(exec: &MySqlExecutor) {
    exec.script(MYSQL_DDL).expect("reset schema");

    let tx = exec.begin().expect("begun");

    insert::<Note>()
        .values(&NewNote {
            title: "dropped".into(),
            pinned: false,
        })
        .affected()
        .execute(&tx)
        .expect("inserted in the transaction");

    let stream = select::<Note>().streamed().execute(&exec);

    drop(tx);
    drop(stream);

    assert!(exec.is_dirty(), "the rollback is owed");

    exec.script("INSERT INTO conformance.notes (title, pinned) VALUES ('script', FALSE)")
        .expect("the script runs");

    let titles: Vec<String> = select::<Note>()
        .all()
        .execute(exec)
        .expect("notes")
        .into_iter()
        .map(|note| note.title)
        .collect();

    assert_eq!(titles, ["script"]);
}

/// Quoted and commented semicolons and `DELIMITER` routine bodies run as
/// written; a script that cannot be split sends nothing.
fn scripts_split_like_the_mysql_client(exec: &Blocking<MySqlExecutor>) {
    exec.0.script(MYSQL_DDL).expect("reset schema");
    exec.0.script(MYSQL_SCRIPT).expect("the script splits");
    pollster::block_on(check_script(exec));

    for (sql, refusal) in REFUSED_MYSQL_SCRIPTS {
        let error = exec.0.script(sql).expect_err("refused");

        assert!(
            matches!(error, MySqlError::Script(e) if e == refusal),
            "{sql}: {error}"
        );
    }

    pollster::block_on(check_script(exec));
}
