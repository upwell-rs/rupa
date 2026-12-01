use rupa::prelude::*;
#[allow(unused_imports)]
use rupa::DatabaseError;
#[derive(Debug, Entity, Gettable, Insertable)]
#[entity(table = "t")]
pub struct Note { #[id(generated)] id: i64, title: String }

#[repository]
pub trait R {
    #[query(upsert, on = title, update = title)]
    fn put(&self, n: &Note) -> Result<u64, DatabaseError>;
}
fn main() {}
