//! Rows written through the generated entities of a SQLite database that SQL,
//! scripted and planned migrations set up read back equal.

use std::fmt::Debug;

use rupa::drivers::sqlite::SqliteExecutor;
use rupa::migrate::sync::Session as _;
use rupa::{CanGet, CanInsert, Entity, Execute as _, Insertable, get, insert};
use rupa_schema_tests::schema::{Blobs, Notes, Readings, Tags};

/// A database the `primary` stream's migrations ran on.
fn migrated() -> SqliteExecutor {
    let mut db = SqliteExecutor::open_in_memory().expect("in-memory database");

    db.apply(&rupa_schema_tests_migrations::primary::catalog().expect("valid catalog"))
        .expect("migrations apply");

    db
}

fn note(title: &str, body: Option<&str>, pinned: bool) -> Notes {
    Notes {
        id: 0,
        title: title.to_owned(),
        body: body.map(str::to_owned),
        pinned,
    }
}

/// Inserts `row`, then checks that the row returned is `row` with the id
/// the database gave it, as `with_id` sets it, and that reading it by that
/// id gives it back.
fn round_trip<E>(db: &SqliteExecutor, row: E, with_id: impl Fn(E, &E) -> E)
where
    E: Entity + CanInsert + CanGet + Insertable<E> + PartialEq + Debug,
{
    let saved = insert::<E>()
        .values(&row)
        .returning_one()
        .execute(db)
        .expect("insert");
    let read = get::<E>(&saved.id()).execute(db).expect("get");

    assert_eq!(with_id(row, &saved), saved);
    assert_eq!(read, Some(saved));
}

/// SQL created and seeded the table, Rust trimmed the title, and SQL
/// dropped `legacy`, all before the build script generated `Notes`.
#[test]
fn migrations_of_every_kind_ran_before_generation() {
    let db = migrated();

    let seed = get::<Notes>(&1).execute(&db).expect("read the seed");

    assert_eq!(
        seed,
        Some(note("seed", None, false)).map(|n| Notes { id: 1, ..n })
    );
}

#[test]
fn a_note_reads_back_equal_with_text_and_null() {
    let db = migrated();
    let long = "å".repeat(100_000);

    for row in [
        note("", None, false),
        note("   ", Some(""), true),
        note(&long, Some(&long), true),
        note("quote ' \" \\ \n \u{1F980}", None, false),
    ] {
        round_trip(&db, row, |row, saved| Notes {
            id: saved.id,
            ..row
        });
    }
}

#[test]
fn bytes_read_back_equal_empty_large_and_null() {
    let db = migrated();
    let large: Vec<u8> = (0..1_000_000_u32).map(|n| (n % 251) as u8).collect();

    for (data, checksum) in [
        (Vec::new(), None),
        (vec![0, 255, 0], Some(vec![])),
        (large, Some(vec![u8::MAX; 32])),
    ] {
        let row = Blobs {
            id: 0,
            name: "blob".to_owned(),
            data: data.into(),
            checksum: checksum.map(Into::into),
        };

        round_trip(&db, row, |row, saved| Blobs {
            id: saved.id,
            ..row
        });
    }
}

#[test]
fn numbers_at_their_limits_read_back_equal() {
    let db = migrated();

    for (value, accepted, remark) in [
        (f64::MAX, i64::MAX, None),
        (f64::MIN, i64::MIN, Some("low")),
        (f64::MIN_POSITIVE, 0, None),
        (-0.1 + f64::EPSILON, -1, Some("")),
    ] {
        let row = Readings {
            id: 0,
            note_id: 1,
            value,
            accepted,
            remark: remark.map(str::to_owned),
        };

        round_trip(&db, row, |row, saved| Readings {
            id: saved.id,
            ..row
        });
    }
}

/// `Tags` comes from the `tags` stream, which the library includes into the
/// module that also holds the `primary` stream's types.
#[test]
fn a_second_stream_in_the_same_module_reads_back_equal() {
    let mut db = SqliteExecutor::open_in_memory().expect("in-memory database");
    let row = Tags {
        id: 0,
        name: "rust".to_owned(),
    };

    db.connection()
        .execute_batch(include_str!("../tags.sql"))
        .expect("create the tags");

    round_trip(&db, row, |row, saved| Tags {
        id: saved.id,
        ..row
    });
}
