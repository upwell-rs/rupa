use std::borrow::Cow;

use rupa::prelude::*;
#[derive(Entity)]
#[entity(table = "t")]
struct User { #[id(generated)] id: i64, email: String, age: i32 }
#[derive(Insertable)]
#[insertable(entity = User)]
struct NewUser<'a> { email: &'a [u8], age: Cow<'a, str> }
fn main() {}
