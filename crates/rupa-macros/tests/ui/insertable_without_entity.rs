use rupa::prelude::*;
#[derive(Entity)]
#[entity(table = "users")]
struct User { #[id] id: i64, email: String }
#[derive(Insertable)]
struct NewUser { email: String }
fn main() {}
