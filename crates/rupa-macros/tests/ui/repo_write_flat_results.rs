//! What only a model with nested rows gives back: the ids of several values,
//! and an update without a count.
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

/// Notes with results that only nested rows give.
#[repository]
pub trait Notes {
    #[query(insert)]
    fn row(&self, note: &NewNote) -> Result<Note, DatabaseError>;

    #[query(insert)]
    fn ids(&self, notes: &[NewNote]) -> Result<Vec<i64>, DatabaseError>;

    #[query(update)]
    fn save(&self, note: &Note) -> Result<(), DatabaseError>;

    #[query(update, returning)]
    fn edit(&self, note: &Note) -> Result<Note, DatabaseError>;
}
fn main() {}
