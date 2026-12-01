use rupa::prelude::*;
#[allow(unused_imports)]
use rupa::DatabaseError;
#[derive(Debug, Entity, Gettable, Deletable)]
#[entity(table = "t")]
pub struct Note { #[id] id: i64, title: String }

#[repository]
pub trait R {
    #[query(get)]
    fn get(&self, id: &str) -> Result<Option<Note>, DatabaseError>;

    #[query(delete, entity = Note)]
    fn remove(&self, id: &[u8]) -> Result<bool, DatabaseError>;
}
fn main() {}
