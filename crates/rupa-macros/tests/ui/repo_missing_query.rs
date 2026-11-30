use rupa::prelude::*;
#[allow(unused_imports)]
use rupa::Error;
#[derive(Debug, Entity)]
#[entity(table = "t")]
pub struct User { #[id] id: i64, email: String }

#[repository]
pub trait R {
    fn a(&self, id: i64) -> Result<Option<User>, Error>;
}
fn main() {}
