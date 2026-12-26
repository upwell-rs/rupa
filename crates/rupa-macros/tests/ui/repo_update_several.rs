use rupa::DatabaseError;
use rupa::prelude::*;
#[derive(Debug, Entity)]
#[entity(table = "notes", insert, update)]
pub struct Note { #[id(generated)] id: i64, title: String }

#[repository]
pub trait Notes {
    #[query(update)]
    fn write(&self, notes: &[Note]) -> Result<(), DatabaseError>;
}
fn main() {}
