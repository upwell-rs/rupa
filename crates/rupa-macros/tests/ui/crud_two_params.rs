use rupa::prelude::*;
#[allow(unused_imports)]
use rupa::DatabaseError;
#[derive(Debug, Entity, Gettable, Insertable)]
#[entity(table = "t")]
pub struct Note { #[id(generated)] id: i64, title: String }
pub struct NotInsertable { pub title: String }

#[repository]
pub trait R {
    #[query(get)]
    fn get(&self, id: i64, other: i64) -> Result<Option<Note>, DatabaseError>;
}
fn main() {}
