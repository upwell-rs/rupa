use rupa::prelude::*;
#[allow(unused_imports)]
use rupa::{DatabaseError, Upserted};
#[derive(Debug, Entity, Insertable, Updatable)]
#[entity(table = "t", get, insert)]
pub struct Note { #[id(generated)] id: i64, title: String, a: i64, b: i64, c: i64, d: i64, e: i64, f: i64, g: i64 }

#[repository]
pub trait R {
    #[query(upsert, on = title, update = a, filter = title == $title)]
    fn put(&self, n: &Note, title: &str) -> Result<u64, DatabaseError>;
}
fn main() {}
