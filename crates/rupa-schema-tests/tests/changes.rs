//! `schema_change!` migrations give the same types from their files, their
//! catalog and their database, and those types read back what they write.

mod common;

use common::generated;
use rupa::DialectId;
use rupa::drivers::sqlite::SqliteExecutor;
use rupa::migrate::sync::Session as _;
use rupa::migrate::{Catalog, VersionScheme};
use rupa_schema_tests_migrations::{Set, under};

/// The types of the `steps` set for SQLite.
mod schema {
    rupa::include_schema!("steps_sqlite_files");
}

common::round_trip_on!(SqliteExecutor);

macro_rules! files_and_catalog_agree {
    ($($stream:literal),+) => {
        $(assert_eq!(
            generated!(concat!($stream, "_files")),
            generated!(concat!($stream, "_catalog")),
            $stream
        );)+
    };
}

#[test]
fn the_files_and_the_catalog_give_the_same_types() {
    files_and_catalog_agree!(
        "steps_postgres",
        "steps_mysql",
        "steps_sqlite",
        "unique_postgres",
        "unique_mysql",
        "composite_postgres"
    );
}

/// SQLite keeps no length of a `VarChar`, no width of an integer and no
/// `bool`, so only the migrations tell those.
#[test]
fn a_database_gives_the_same_types_apart_from_what_sqlite_keeps_no_record_of() {
    let lost = [
        (
            "full_name: __rupa::VarChar<80>",
            "full_name: ::std::string::String",
        ),
        (
            "email: ::std::option::Option<__rupa::VarChar<120>>",
            "email: ::std::option::Option<::std::string::String>",
        ),
        ("visits: i32", "visits: i64"),
        ("quantity: i32", "quantity: i64"),
        ("open: bool", "open: i64"),
    ];
    let expected = lost.iter().fold(
        generated!("steps_sqlite_files").to_owned(),
        |source, (told, kept)| {
            assert_eq!(source.matches(told).count(), 1, "{told}");

            source.replace(told, kept)
        },
    );

    assert_eq!(expected, generated!("steps_sqlite_database"));
}

#[test]
fn rows_of_the_types_read_back_equal() {
    let mut db = SqliteExecutor::open_in_memory().expect("in-memory database");
    let entries = under(DialectId::Sqlite, Set::Steps);
    let catalog = Catalog::new("steps", VersionScheme::Numbered, &entries).expect("valid catalog");

    db.apply(&catalog).expect("migrations apply");

    common::round_trip_steps!(&db, schema);
}
