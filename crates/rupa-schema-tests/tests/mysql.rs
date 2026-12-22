//! Generating from a MySQL database that planned migrations set up, in a
//! container.

mod common;

use std::thread;
use std::time::Duration;

use rupa::drivers::mysql::MySqlExecutor;
use rupa::migrate::sync::Session as _;
use testcontainers_modules::mysql::Mysql;
use testcontainers_modules::testcontainers::ImageExt;
use testcontainers_modules::testcontainers::core::Mount;
use testcontainers_modules::testcontainers::runners::SyncRunner;

#[test]
fn entities_are_generated_from_migrated_tables() {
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
    // MySQL restarts once while it initializes, so retry until it accepts.
    let mut session = (0..60)
        .find_map(|_| {
            MySqlExecutor::connect(opts.clone())
                .inspect_err(|_| thread::sleep(Duration::from_millis(500)))
                .ok()
        })
        .expect("connect");

    session
        .apply(&rupa_schema_tests_migrations::portable::catalog().expect("valid catalog"))
        .expect("planned migrations apply");

    let source = common::generate("mysql", &url);

    common::assert_has(
        &source,
        &[
            "pub struct Accounts",
            "pub struct Logins",
            "__rupa::VarChar<80>",
            "#[column(references = Accounts)]",
        ],
    );
}
