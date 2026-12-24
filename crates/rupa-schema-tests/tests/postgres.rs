//! Generating from a PostgreSQL database that planned migrations and SQL set
//! up, in a container.

mod common;

use postgres::NoTls;
use rupa::VarChar;
use rupa::drivers::postgres_sync::PgExecutor;
use rupa::migrate::sync::Session as _;
use testcontainers_modules::postgres::Postgres;
use testcontainers_modules::testcontainers::runners::SyncRunner;
use testcontainers_modules::testcontainers::{Container, ImageExt};

use schema::{Address, Mood, Profiles, Shipment};

/// What the generator wrote for this file's server, as pinned.
mod schema {
    #[allow(unused_imports)]
    use rupa::__schema_alias::*;

    include!("generated/postgres.rs");
}

/// The application's enum of `sales.priority`, which the generated code
/// uses instead of one of its own and checks the labels of.
#[derive(rupa::EnumValue, Debug, Clone, Copy, PartialEq)]
#[enum_value(schema = "sales", name = "priority", rename_all = "lowercase")]
pub enum Priority {
    Low,
    High,
}

common::round_trip_on!(PgExecutor);

/// The generated source is the pinned one, whose entities, enums and
/// composites write rows that read back equal.
#[test]
fn rows_of_generated_types_read_back_equal() {
    let (_node, url) = migrated();
    let db = PgExecutor::new(postgres::Client::connect(&url, NoTls).expect("connect"));

    common::assert_pinned("postgres", &common::generate("postgres", &url));
    round_trip(
        &db,
        &[
            profile(1, Mood::VerySad, None),
            profile(2, Mood::InProgress, Some(home())),
        ],
    );
}

/// An address with every field set.
fn home() -> Address {
    Address {
        street: Some("Main Street 1".to_owned()),
        zip_code: Some(VarChar::new("123 45").expect("ten characters at most")),
        mood: Some(Mood::Happy),
        lines: Some(vec!["c/o Ada".to_owned(), String::new()]),
    }
}

/// A profile `id` of `mood`, living at `home`, with a shipment from there
/// and one of nothing but `NULL`s.
fn profile(id: i64, mood: Mood, home: Option<Address>) -> Profiles {
    let shipment = Shipment {
        origin: home.clone(),
        stops: Some(home.clone().into_iter().collect()),
    };
    let empty = Shipment {
        origin: None,
        stops: None,
    };

    Profiles {
        id,
        mood,
        moods: Some(vec![mood, Mood::Happy]),
        home,
        shipments: vec![shipment, empty],
        email: format!("{id}@example.com"),
        priority: Priority::High,
    }
}

/// A PostgreSQL server in a container that the `portable` stream's
/// migrations ran on, with the tables and types of `fixtures/postgres.sql`,
/// and its url.
fn migrated() -> (Container<Postgres>, String) {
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
    postgres::Client::connect(&url, NoTls)
        .expect("connect")
        .batch_execute(include_str!("fixtures/postgres.sql"))
        .expect("create the tables and types no migration has");

    (node, url)
}
