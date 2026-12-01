use rupa::prelude::*;
#[allow(unused_imports)]
use rupa::DatabaseError;
#[derive(Debug, Entity)]
#[entity(table = "t")]
pub struct User { #[id] id: i64, email: String }

#[repository]
pub trait R {
    #[query(crate = rupa::core, filter = id == $id)]
    fn a(&self, id: i64) -> Result<Option<User>, DatabaseError>;
}
fn main() {}
