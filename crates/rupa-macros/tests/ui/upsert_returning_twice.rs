use rupa::prelude::*;
#[allow(unused_imports)]
use rupa::{DatabaseError, Upserted};
#[derive(Debug, Entity, Gettable, Insertable, Updatable)]
#[entity(table = "t")]
pub struct Note { #[id(generated)] id: i64, title: String, a: i64, b: i64, c: i64, d: i64, e: i64, f: i64, g: i64 }

#[repository]
pub trait R {
    #[query(upsert, on = title, update = a, returning, returning)]
    fn put(&self, n: &Note) -> Result<Option<Note>, DatabaseError>;
}
fn main() {}
