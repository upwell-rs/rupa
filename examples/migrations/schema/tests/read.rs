//! Notes and tags, written and read through the generated entities.

use rupa::drivers::sqlite::SqliteExecutor;
use rupa::migrate::sync::Session as _;
use rupa::{Execute as _, ExprOps as _, get, insert, select};
use rupa_example_schema::schema::{Note, Tag};

#[test]
fn notes_and_tags_read_back_through_the_generated_entities() {
    let catalog = db::migrations::catalog().expect("generated catalog validates");
    let mut database = SqliteExecutor::open_in_memory().expect("SQLite connection");

    database.apply(&catalog).expect("migrations apply");

    let note = insert::<Note>()
        .values(&Note {
            id: 0,
            title: "Groceries".to_owned(),
            slug: None,
            pinned: true,
        })
        .returning_one()
        .execute(&database)
        .expect("insert a note");
    let tag = insert::<Tag>()
        .values(&Tag {
            id: 0,
            note_id: note.id,
            label: "home".to_owned(),
        })
        .returning_one()
        .execute(&database)
        .expect("insert a tag");

    let read = get::<Note>(&note.id)
        .execute(&database)
        .expect("get the note");
    let tags = select::<Tag>()
        .filter(Tag::NOTE_ID.eq(note.id))
        .all()
        .execute(&database)
        .expect("select its tags");

    assert_eq!(read.map(|note| note.title).as_deref(), Some("Groceries"));
    assert_eq!(
        tags.iter()
            .map(|tag| tag.label.as_str())
            .collect::<Vec<_>>(),
        ["home"]
    );
    assert_eq!(tag.note_id, note.id);
    assert!(
        !note.pinned,
        "`pinned` has a default, so an insert doesn't send it"
    );
}
