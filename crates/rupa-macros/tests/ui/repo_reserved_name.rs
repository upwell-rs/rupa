use rupa::prelude::*;
#[allow(unused_imports)]
use rupa::DatabaseError;
#[derive(Debug, Entity)]
#[entity(table = "t")]
pub struct User { #[id] id: i64, email: String }

#[repository]
pub trait R: Send + Sync {
    #[query(filter = id == $id)]
    async fn commit(&self, id: i64) -> Result<Option<User>, DatabaseError>;
}
fn main() {}
