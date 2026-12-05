use rupa::prelude::*;
#[derive(Entity, Updatable)]
#[entity(table = "users")]
struct User { #[id] id: i64, email: String }
fn main() {}
