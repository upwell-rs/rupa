//! An insert of several values can't return one id.
use rupa::DatabaseError;
use rupa::prelude::*;
/// A note.
#[derive(Debug, Entity)]
#[entity(table = "notes", insert, update)]
pub struct Note { #[id(generated)] id: i64, title: String }

/// Notes written by one method.
#[repository]
pub trait Notes {
    #[query(insert)]
    fn write(&self, notes: &[Note]) -> Result<i64, DatabaseError>;
}
fn main() {}
