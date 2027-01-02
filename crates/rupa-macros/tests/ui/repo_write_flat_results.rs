//! What a shape doesn't give back: rows without `returning`, a wrong id, and an
//! update without a count.
use rupa::DatabaseError;
use rupa::prelude::*;

/// A note.
#[derive(Debug, Entity)]
#[entity(table = "notes", insert, update)]
pub struct Note { #[id(generated)] id: i64, title: String }

/// A note to insert.
#[derive(Insertable)]
#[insertable(entity = Note)]
pub struct NewNote { title: String }

/// Notes with results that a shape doesn't give.
#[repository]
pub trait Notes {
    #[query(insert)]
    fn row(&self, note: &NewNote) -> Result<Note, DatabaseError>;

    #[query(insert)]
    fn ids(&self, notes: &[NewNote]) -> Result<Vec<String>, DatabaseError>;

    #[query(update)]
    fn save(&self, note: &Note) -> Result<(), DatabaseError>;

    #[query(update, returning)]
    fn edit(&self, note: &Note) -> Result<Note, DatabaseError>;
}
fn main() {}
