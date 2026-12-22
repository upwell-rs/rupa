//! Rows written through the generated entities of a SQLite database that SQL,
//! scripted and planned migrations set up read back equal.

use rupa::drivers::sqlite::SqliteExecutor;
use rupa::migrate::sync::Session as _;
use rupa::{Execute as _, get, insert};
use rupa_schema_tests::schema::{Blobs, Notes, Readings};

/// A database the migrations ran on.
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

#[test]
fn migrations_of_every_kind_ran_before_generation() {
    let db = migrated();

    let seed = get::<Notes>(&1).execute(&db).expect("read the seed");

    // SQL created and seeded it, Rust trimmed the title, SQL dropped `legacy`.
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
        let saved = insert::<Notes>()
            .value(&row)
            .returning_one()
            .execute(&db)
            .expect("insert");
        let read = get::<Notes>(&saved.id).execute(&db).expect("get");

        assert_eq!(
            Notes {
                id: saved.id,
                ..row
            },
            saved
        );
        assert_eq!(read, Some(saved));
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
        let saved = insert::<Blobs>()
            .value(&row)
            .returning_one()
            .execute(&db)
            .expect("insert");

        assert_eq!(
            Blobs {
                id: saved.id,
                ..row
            },
            saved
        );
        assert_eq!(
            get::<Blobs>(&saved.id).execute(&db).expect("get"),
            Some(saved)
        );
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
        let saved = insert::<Readings>()
            .value(&row)
            .returning_one()
            .execute(&db)
            .expect("insert");

        assert_eq!(
            Readings {
                id: saved.id,
                ..row
            },
            saved
        );
        assert_eq!(
            get::<Readings>(&saved.id).execute(&db).expect("get"),
            Some(saved)
        );
    }
}
