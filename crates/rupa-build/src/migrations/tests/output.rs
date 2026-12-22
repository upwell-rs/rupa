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
