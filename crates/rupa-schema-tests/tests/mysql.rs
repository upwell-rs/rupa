//! Generating from MySQL databases that planned and `schema_change!`
//! migrations set up, in containers.

mod common;

use std::thread;
use std::time::Duration;

use enumset::EnumSet;
use mysql::prelude::Queryable as _;
use rupa::DialectId;
use rupa::drivers::mysql::MySqlExecutor;
use rupa::migrate::sync::Session as _;
use rupa::migrate::{Catalog, VersionScheme};
use rupa_schema_tests_migrations::under;
use testcontainers_modules::mysql::Mysql;
use testcontainers_modules::testcontainers::core::Mount;
use testcontainers_modules::testcontainers::runners::SyncRunner;
use testcontainers_modules::testcontainers::{Container, ImageExt};

use schema::{Invoices, InvoicesTags, Orders, OrdersFlags, Status};

/// What the generator wrote for this file's server, as pinned.
mod schema {
    #[allow(unused_imports)]
    use rupa::__schema_alias::*;

    include!("generated/mysql.rs");
}

/// The types of the sets of `schema_change!` migrations, from their files.
mod steps {
    rupa::include_schema!("steps_mysql_files");
}

mod unique {
    rupa::include_schema!("unique_mysql_files");
}

common::round_trip_on!(MySqlExecutor);

use common::generated;

/// The generated source is the pinned one, whose entities, the enum both
/// `status` columns share and the sets write rows that read back equal,
/// a set's bits following a label added before the others.
#[test]
fn rows_of_generated_types_read_back_equal() {
    let (_node, url) = migrated();
    let mut db = connect(&mysql::Opts::from_url(&url).expect("url"));
    let orders = [
        Orders {
            id: 1,
            status: Status::InProgress,
            flags: Some(OrdersFlags::Fragile | OrdersFlags::Gift),
        },
        Orders {
            id: 2,
            status: Status::Done,
            flags: None,
        },
    ];
    let invoices = [
        Invoices {
            id: 1,
            status: Status::New,
            tags: EnumSet::all(),
        },
        Invoices {
            id: 2,
            status: Status::Done,
            tags: EnumSet::empty() | InvoicesTags::Urgent,
        },
    ];

    common::assert_pinned("mysql", &common::generate("mysql", &url, None));
    round_trip(&db, &orders);
    round_trip(&db, &invoices);

    let stored: Option<String> = db
        .connection()
        .query_first("SELECT flags FROM orders WHERE id = 1")
        .expect("read the set as MySQL stores it");

    assert_eq!(stored.as_deref(), Some("fragile,gift"));
}

/// Each set's database gives the types its files do, which write rows that
/// read back equal.
#[test]
fn schema_changes_give_the_same_types_from_the_database() {
    let (_node, url) = start();
    let mut admin = connect(&mysql::Opts::from_url(&url).expect("url"));
    let mut run = |set: &str, files: &str| {
        let url = url.replace("/test", &format!("/{set}"));
        let entries = under(DialectId::MySql, set);
        let catalog = Catalog::new(set, VersionScheme::Numbered, &entries).expect("valid catalog");

        admin
            .connection()
            .query_drop(format!("CREATE DATABASE `{set}`"))
            .expect("create the database");

        let mut db = connect(&mysql::Opts::from_url(&url).expect("url"));

        db.apply(&catalog).expect("migrations apply");
        assert_eq!(
            common::below_header(&common::generate("mysql", &url, Some(set))),
            files,
            "{set}"
        );

        db
    };
    let steps_db = run("steps", generated!("steps_mysql_files"));
    let unique_db = run("unique", generated!("unique_mysql_files"));

    common::round_trip_steps!(&steps_db, steps);
    common::round_trip_codes!(&unique_db, unique);
}

/// A MySQL server in a container, and the url of its `test` database.
fn start() -> (Container<Mysql>, String) {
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

    (node, url)
}

/// A MySQL server in a container that the `portable` stream's migrations
/// ran on, with the tables of `fixtures/mysql.sql`, and its url.
fn migrated() -> (Container<Mysql>, String) {
    let (node, url) = start();
    let mut session = connect(&mysql::Opts::from_url(&url).expect("url"));

    session
        .apply(&rupa_schema_tests_migrations::portable::catalog().expect("valid catalog"))
        .expect("planned migrations apply");
    session
        .connection()
        .query_drop(include_str!("fixtures/mysql.sql"))
        .expect("create the tables no migration has");

    (node, url)
}

/// A connection to the server of `opts`. MySQL restarts once while it
/// initializes, so this retries until it accepts.
fn connect(opts: &mysql::Opts) -> MySqlExecutor {
    (0..60)
        .find_map(|_| {
            MySqlExecutor::connect(opts.clone())
                .inspect_err(|_| thread::sleep(Duration::from_millis(500)))
                .ok()
        })
        .expect("connect")
}
