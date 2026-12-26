//! Several updates of a shape return a count, not `()`.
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
    fn write(&self, notes: &[Note]) -> Result<(), DatabaseError>;
}
fn main() {}
