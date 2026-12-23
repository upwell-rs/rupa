//! The catalog source, pinned in tests/generated/.

use super::*;

#[test]
fn the_catalog_source_is_pinned_whatever_the_features() {
    let fixture = Fixture::new(&[
        (
            "1_create_notes.sql",
            "-- Create the notes table.\nCREATE TABLE notes (id integer PRIMARY KEY, title text);\n",
        ),
        ("1_create_notes.down.sql", "DROP TABLE notes;\n"),
        (
            "2_index_notes.sql",
            "-- rupa: { policy: nontransactional }\nCREATE INDEX notes_title ON notes (title);\n",
        ),
        (
            "2_index_notes.snapshot.sql",
            "CREATE TABLE notes (id integer PRIMARY KEY, title text);\nCREATE INDEX notes_title ON notes (title);\n",
        ),
    ]);

    let source = Migrations::new("primary")
        .generate(fixture.path())
        .expect("generated catalog");

    crate::golden::check("catalog", &source);
}

/// The stream and the migrations are checked before `OUT_DIR` is read, so a
/// build script outside Cargo, as this test runs, hears of them first.
#[test]
fn a_missing_out_dir_is_reported_once_the_catalog_generates() {
    let valid = Fixture::new(&[("1_create_notes.sql", "CREATE TABLE notes (id integer);\n")]);
    let duplicate = Fixture::new(&[
        ("1_create_notes.sql", "CREATE TABLE notes (id integer);\n"),
        ("1_create_tags.sql", "CREATE TABLE tags (id integer);\n"),
    ]);

    assert!(
        std::env::var_os("OUT_DIR").is_none(),
        "tests run without OUT_DIR"
    );
    assert!(matches!(
        Migrations::new("a/b").dir(valid.path()).compile(),
        Err(Error::Stream(stream)) if stream == "a/b"
    ));
    assert!(matches!(
        Migrations::new("primary").dir(duplicate.path()).compile(),
        Err(Error::Duplicate { .. })
    ));
    assert!(matches!(
        Migrations::new("primary").dir(valid.path()).compile(),
        Err(Error::Env("OUT_DIR"))
    ));
}
