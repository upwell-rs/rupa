use rupa::prelude::*;
#[derive(Entity)]
#[entity(table = "t")]
struct User { #[id] id: i64, email: String, nick: String }
#[derive(Insertable)]
#[insertable(entity = User, from)]
struct NewUser<'a> { id: i64, email: String, nick: &'a str }
#[derive(Updatable)]
#[updatable(entity = User, from)]
struct Rename<'a, 'b> { #[id] id: i64, email: Option<&'a str>, nick: Option<&'b str> }
fn main() {}
