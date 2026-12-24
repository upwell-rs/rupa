//! Helpers the integration tests share.

use std::thread;
use std::time::Duration;

use rupa::FromRow;
use rupa::core::{ResultError, Row, SqlType, Value};
use rupa_driver_mysql::MySqlExecutor;
use testcontainers_modules::mysql::Mysql;
use testcontainers_modules::testcontainers::core::Mount;
use testcontainers_modules::testcontainers::runners::SyncRunner;
use testcontainers_modules::testcontainers::{Container, ImageExt};

/// The one integer column of a row.
#[allow(
    dead_code,
    reason = "each test binary uses what it needs of these helpers"
)]
#[derive(Debug, PartialEq)]
pub struct Count(pub i64);

impl FromRow for Count {
    fn from_row(row: &dyn Row) -> Result<Self, ResultError> {
        match row.get(0, SqlType::I64)? {
            Value::I64(n) => Ok(Count(n)),
            _ => Err(ResultError::ShapeMismatch),
        }
    }
}

/// A running MySQL container, stopped when it is dropped.
pub struct Server {
    #[allow(
        dead_code,
        reason = "each test binary uses what it needs of these helpers"
    )]
    pub url: String,
    pub opts: mysql::Opts,
    _node: Container<Mysql>,
}

impl Server {
    /// Starts the MySQL image this run tests.
    pub fn start() -> Self {
        let node = Mysql::default()
            .with_tag(rupa_conformance::images::mysql())
            .with_cmd(rupa_conformance::images::MYSQL_ARGS)
            .with_mount(Mount::tmpfs_mount(rupa_conformance::images::MYSQL_DATA_DIR))
            .start()
            .expect("start mysql container");
        let url = format!(
            "mysql://root@127.0.0.1:{}/test",
            node.get_host_port_ipv4(3306).expect("port")
        );
        let opts = mysql::Opts::from_url(&url).expect("url");

        Self {
            url,
            opts,
            _node: node,
        }
    }

    /// An executor on the server. MySQL restarts once during
    /// initialization, so this retries until it accepts.
    pub fn connect(&self) -> MySqlExecutor {
        (0..60)
            .find_map(|_| {
                MySqlExecutor::connect(self.opts.clone())
                    .inspect_err(|_| thread::sleep(Duration::from_millis(500)))
                    .ok()
            })
            .expect("connect")
    }
}
