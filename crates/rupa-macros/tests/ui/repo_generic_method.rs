use rupa::prelude::*;
#[allow(unused_imports)]
use rupa::DatabaseError;
#[derive(Debug, Entity)]
#[entity(table = "t")]
pub struct User { #[id] id: i64, email: String }

#[repository]
pub trait R: Send + Sync {
    #[query(filter = id == $id)]
    async fn by_id<I: Into<i64> + Send>(&self, id: I) -> Result<Option<User>, DatabaseError>;
}
fn main() {}
