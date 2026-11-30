use rupa::prelude::*;
#[allow(unused_imports)]
use rupa::DynError;
#[derive(Debug, Entity, Gettable, Deletable)]
#[entity(table = "t")]
pub struct Note { #[id] id: i64, title: String }

#[repository]
pub trait R {
    #[query(get)]
    fn get(&self, id: &str) -> Result<Option<Note>, DynError>;

    #[query(delete, entity = Note)]
    fn remove(&self, id: &[u8]) -> Result<bool, DynError>;
}
fn main() {}
