use rupa::prelude::*;
#[allow(unused_imports)]
use rupa::DatabaseError;
#[derive(Debug, Entity)]
#[entity(table = "t", insert)]
pub struct User { #[id] id: i64, email: String }
#[derive(Insertable)]
#[insertable(entity = User)]
pub struct NewUser<E> { id: i64, email: E }

#[repository]
pub trait Users {
    #[query(insert)]
    fn add(&self, user: &NewUser<i32>) -> Result<u64, DatabaseError>;
}
fn main() {}
