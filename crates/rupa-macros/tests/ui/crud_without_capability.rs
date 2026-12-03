use rupa::prelude::*;
#[allow(unused_imports)]
use rupa::DatabaseError;
#[derive(Debug, Entity)]
#[entity(table = "t")]
pub struct Note { #[id(generated)] id: i64, title: String }
#[derive(Insertable)]
#[insertable(entity = Note)]
pub struct NewNote { title: String }

#[repository]
pub trait R {
    #[query(get)]
    fn find(&self, id: i64) -> Result<Option<Note>, DatabaseError>;

    #[query(insert)]
    fn create(&self, n: &NewNote) -> Result<u64, DatabaseError>;

    #[query(delete, entity = Note)]
    fn remove(&self, id: i64) -> Result<bool, DatabaseError>;

    #[query(delete)]
    fn remove_note(&self, n: &Note) -> Result<bool, DatabaseError>;

    #[query(delete, entity = Note, filter = title == $title)]
    fn remove_titled(&self, title: &str) -> Result<u64, DatabaseError>;
}
fn main() {}
