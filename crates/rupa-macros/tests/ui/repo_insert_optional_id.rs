use rupa::DatabaseError;
use rupa::prelude::*;
#[derive(Debug, Entity)]
#[entity(table = "notes", insert, update)]
pub struct Note { #[id(generated)] id: i64, title: String }

#[repository]
pub trait Notes {
    #[query(insert)]
    fn write(&self, note: &Note) -> Result<Option<i64>, DatabaseError>;
}
fn main() {}
