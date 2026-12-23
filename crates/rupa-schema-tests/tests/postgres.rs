//! Generating from a PostgreSQL database that planned migrations and SQL set
//! up, in a container, and from one that `schema_change!` migrations set up.

mod common;

use postgres::NoTls;
use rupa::drivers::postgres_sync::PgExecutor;
use rupa::migrate::sync::Session as _;
use rupa::migrate::{Catalog, VersionScheme};
use rupa::{DialectId, VarChar};
use rupa_schema_tests_migrations::under;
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

/// The types of the sets of `schema_change!` migrations, from their files.
mod steps {
    rupa::include_schema!("steps_postgres_files");
}

mod unique {
    rupa::include_schema!("unique_postgres_files");
}

mod composite {
    rupa::include_schema!("composite_postgres_files");
}

common::round_trip_on!(PgExecutor);

use common::generated;

/// The generated source is the pinned one, whose entities, enums and
/// composites write rows that read back equal.
#[test]
fn rows_of_generated_types_read_back_equal() {
    let (_node, url) = migrated();
    let db = PgExecutor::new(postgres::Client::connect(&url, NoTls).expect("connect"));

    common::assert_pinned("postgres", &common::generate("postgres", &url, None));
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

/// Each set's database gives the types its files do, which write rows that
/// read back equal.
#[test]
fn schema_changes_give_the_same_types_from_the_database() {
    let (_node, url) = start();
    let mut admin = postgres::Client::connect(&url, NoTls).expect("connect");
    let mut run = |set: &str, files: &str| {
        let (server, _) = url.rsplit_once('/').expect("a database in the url");
        let url = format!("{server}/{set}");
        let entries = under(DialectId::Postgres, set);
        let catalog = Catalog::new(set, VersionScheme::Numbered, &entries).expect("valid catalog");

        admin
            .batch_execute(&format!("CREATE DATABASE \"{set}\""))
            .expect("create the database");

        let mut db = PgExecutor::new(postgres::Client::connect(&url, NoTls).expect("connect"));

        db.apply(&catalog).expect("migrations apply");
        assert_eq!(
            common::below_header(&common::generate("postgres", &url, Some(set))),
            files,
            "{set}"
        );

        db
    };
    let steps_db = run("steps", generated!("steps_postgres_files"));
    let unique_db = run("unique", generated!("unique_postgres_files"));
    let composite_db = run("composite", generated!("composite_postgres_files"));

    common::round_trip_steps!(&steps_db, steps);
    common::round_trip_codes!(&unique_db, unique);
    round_trip(
        &composite_db,
        &[
            composite::Homes { id: 1, place: None },
            composite::Homes {
                id: 2,
                place: Some(composite::Place {
                    road: Some("Main Street".to_owned()),
                    floor: Some(i64::MAX),
                    city: None,
                }),
            },
        ],
    );
}

/// A PostgreSQL server in a container, and its url.
fn start() -> (Container<Postgres>, String) {
    let node = Postgres::default()
        .with_tag(rupa_conformance::images::postgres())
        .start()
        .expect("start postgres container");
    let url = format!(
        "postgres://postgres:postgres@{}:{}/postgres",
        node.get_host().expect("host"),
        node.get_host_port_ipv4(5432).expect("port")
    );

    (node, url)
}

/// A PostgreSQL server in a container that the `portable` stream's
/// migrations ran on, with the tables and types of `fixtures/postgres.sql`,
/// and its url.
fn migrated() -> (Container<Postgres>, String) {
    let (node, url) = start();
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
