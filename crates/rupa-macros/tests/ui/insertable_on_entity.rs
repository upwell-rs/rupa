use rupa::prelude::*;
#[derive(Entity, Insertable)]
#[entity(table = "users", insert)]
struct User { #[id] id: i64, email: String }
fn main() {}
