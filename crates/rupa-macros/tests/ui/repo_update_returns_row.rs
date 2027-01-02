//! An update without `returning` can't return a row.
use rupa::DatabaseError;
use rupa::prelude::*;
/// A note.
#[derive(Debug, Entity)]
#[entity(table = "notes", insert, update)]
pub struct Note { #[id(generated)] id: i64, title: String }

/// Notes written by one method.
#[repository]
pub trait Notes {
    #[query(update)]
    fn write(&self, note: &Note) -> Result<Note, DatabaseError>;
}
fn main() {}
