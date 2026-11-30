use rupa::prelude::*;
#[allow(unused_imports)]
use rupa::Error;
#[derive(Debug, Entity, Gettable)]
#[entity(table = "t")]
pub struct Entry { #[id] stack: String, #[id] key: i64, value: String }

#[repository]
pub trait R {
    #[query(get)]
    fn entry(&self, key: (i64, &str)) -> Result<Option<Entry>, Error>;
}

fn main() {
    let _ = get::<Entry>(&("main", "a.b"));
    let _ = get::<Entry>(&"main");
}
