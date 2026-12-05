use rupa::prelude::*;
#[allow(unused_imports)]
use rupa::DatabaseError;
#[derive(Debug, Entity)]
#[entity(table = "t", get, insert, update)]
pub struct Note { #[id(generated)] id: i64, title: String }

#[repository]
pub trait R {
    #[query(upsert, on = title, update = title)]
    fn put(&self, n: &Note) -> Result<Option<Note>, DatabaseError>;
}
fn main() {}
