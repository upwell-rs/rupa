//! `notes.legacy` was dropped by the last migration, so the generated `Notes`
//! no longer has it.

use rupa_schema_tests::schema::Notes;

fn main() {
    let _ = Notes::LEGACY;

    let note = Notes {
        id: 1,
        title: String::new(),
        body: None,
        pinned: false,
        legacy: None,
    };

    let _ = note.legacy;
}
