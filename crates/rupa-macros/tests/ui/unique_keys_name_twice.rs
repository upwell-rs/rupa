use rupa::prelude::*;
#[derive(Debug, Entity)]
#[entity(table = "t", unique_keys("t_key" = title, "t_key" = slug))]
pub struct Note { #[id(generated)] id: i64, title: String, slug: String }
fn main() {}
