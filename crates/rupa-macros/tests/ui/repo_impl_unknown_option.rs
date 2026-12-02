use rupa::prelude::*;
#[allow(unused_imports)]
use rupa::DatabaseError;
#[derive(Debug, Entity)]
#[entity(table = "t")]
pub struct User { #[id] id: i64, email: String }

#[repository]
pub trait R: Send + Sync {
    #[query(filter = id == $id)]
    async fn a(&self, id: i64) -> Result<Option<User>, DatabaseError>;
}

pub struct Fake;

#[repository(dyn_compatible)]
impl R for Fake {
    fn a(&self, _id: i64) -> rupa::RepoFuture<'_, Result<Option<User>, DatabaseError>> {
        rupa::RepoFuture::new(async { Ok(None) })
    }
}
fn main() {}
