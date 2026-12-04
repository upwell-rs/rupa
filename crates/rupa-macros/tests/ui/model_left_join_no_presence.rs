use rupa::prelude::*;

#[derive(Debug, Entity)]
#[entity(table = "users")]
pub struct User { #[id] id: i64, name: String, note_id: Option<i64> }

rupa::table!(
    /// A table with neither an id nor a column that is never `NULL`.
    pub Notes = "notes" {
        id: Option<i64>,
        text: Option<String>,
    }
);

#[derive(Model)]
#[model(entity = Notes)]
pub struct Note { id: Option<i64>, text: Option<String> }

#[derive(Model)]
#[model(entity = User)]
pub struct Noted {
    name: String,
    #[left_join(on = note::id == note_id)]
    note: Option<Note>,
}

fn main() {
    let _ = select::<Noted>();
}
