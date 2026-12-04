use rupa::prelude::*;
#[allow(unused_imports)]
use rupa::DatabaseError;
#[derive(Debug, Entity, Insertable, Updatable)]
#[entity(table = "t", get, insert)]
pub struct Note { #[id(generated)] id: i64, title: String }

#[repository]
pub trait R {
    #[query(insert, on = title, do_nothing)]
    fn put(&self, n: &Note) -> Result<u64, DatabaseError>;
}
fn main() {}
