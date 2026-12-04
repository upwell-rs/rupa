//! The conformance suite against a real MySQL 8 (Docker): on one executor,
//! then through the registry's pooled `Database`.

use rupa::asynchronous::Blocking;
use rupa::sync::TxConnection;
use rupa::{DbConfig, MySqlOptions, Registry};
use rupa_conformance::scripts::{MYSQL_SCRIPT, REFUSED_MYSQL_SCRIPTS, check_script};
use rupa_conformance::{Harness, MYSQL_DDL};
use rupa_driver_mysql::{MySqlDriver, MySqlError, MySqlExecutor};
use testcontainers_modules::mysql::Mysql;
use testcontainers_modules::testcontainers::ImageExt;
use testcontainers_modules::testcontainers::runners::SyncRunner;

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
    let node = Mysql::default()
        .with_tag(rupa_conformance::images::mysql())
        .start()
        .expect("start mysql container");
    let url = format!(
        "mysql://root@127.0.0.1:{}/test",
        node.get_host_port_ipv4(3306).unwrap()
    );
    let opts = mysql::Opts::from_url(&url).unwrap();
    // MySQL restarts once during initialization; retry until it accepts.
    let exec = (0..60)
        .find_map(|_| {
            MySqlExecutor::connect(opts.clone())
                .inspect_err(|_| std::thread::sleep(std::time::Duration::from_millis(500)))
                .ok()
        })
        .expect("connect");
    let mut h = My(Blocking(exec));
    pollster::block_on(rupa_conformance::run(&mut h));
    pollster::block_on(rupa_conformance::run_transactions(&mut h));

    scripts_split_like_the_mysql_client(&h.0);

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

    let config = DbConfig::new(&url).max_connections(3).driver(MySqlOptions {
        statement_cache_size: Some(64),
        init: vec!["SET time_zone = '+00:00'".into()],
    });
    let db = pollster::block_on(Registry::new().with(MySqlDriver).connect(&config)).expect("pool");
    pollster::block_on(rupa_conformance::run_database(&db, MYSQL_DDL));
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
