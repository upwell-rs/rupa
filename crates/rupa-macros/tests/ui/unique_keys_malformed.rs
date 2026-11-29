use rupa::prelude::*;
#[derive(Debug, Entity)]
#[entity(table = "t", unique_keys(title = slug))]
pub struct Note { #[id(generated)] id: i64, title: String, slug: String }
fn main() {}
