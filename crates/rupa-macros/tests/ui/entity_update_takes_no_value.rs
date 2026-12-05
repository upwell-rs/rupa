use rupa::prelude::*;
#[derive(Entity)]
#[entity(table = "users", update(columns))]
struct User { #[id] id: i64, email: String }
fn main() {}
