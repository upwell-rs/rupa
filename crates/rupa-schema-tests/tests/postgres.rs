//! Generating from a PostgreSQL database that planned migrations and SQL set
//! up, in a container.

mod common;

use postgres::NoTls;
use rupa::drivers::postgres_sync::PgExecutor;
use rupa::migrate::sync::Session as _;
use testcontainers_modules::postgres::Postgres;
use testcontainers_modules::testcontainers::ImageExt;
use testcontainers_modules::testcontainers::runners::SyncRunner;

#[test]
fn entities_are_generated_from_migrated_tables_and_arrays() {
    let node = Postgres::default()
        .with_tag(rupa_conformance::images::postgres())
        .start()
        .expect("start postgres container");
    let url = format!(
        "postgres://postgres:postgres@{}:{}/postgres",
        node.get_host().expect("host"),
        node.get_host_port_ipv4(5432).expect("port")
    );
    let mut session = PgExecutor::new(postgres::Client::connect(&url, NoTls).expect("connect"));
    session
        .apply(&rupa_schema_tests_migrations::portable::catalog().expect("valid catalog"))
        .expect("planned migrations apply");

    // Not a migration's table: the arrays are PostgreSQL's alone.
    postgres::Client::connect(&url, NoTls)
        .expect("connect")
        .batch_execute(
            "CREATE TABLE tagged (id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY, \
             labels text[] NOT NULL, scores double precision[])",
        )
        .expect("create the table of arrays");

    let source = common::generate("postgres", &url);

    common::assert_has(
        &source,
        &[
            "pub struct Accounts",
            "pub struct Logins",
            "pub struct Tagged",
            "__rupa::VarChar<80>",
            "#[column(references = Accounts)]",
            "pub labels: ::std::vec::Vec<::std::string::String>",
            "pub scores: ::std::option::Option<::std::vec::Vec<f64>>",
        ],
    );
}
