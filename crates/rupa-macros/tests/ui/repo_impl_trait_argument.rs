use rupa::prelude::*;
#[allow(unused_imports)]
use rupa::DatabaseError;
#[derive(Debug, Entity)]
#[entity(table = "t")]
pub struct User { #[id] id: i64, email: String }

#[repository]
pub trait R: Send + Sync {
    #[query(filter = email == $email)]
    fn by_email(&self, email: Option<impl AsRef<str>>) -> Result<Vec<User>, DatabaseError>;
}
fn main() {}
