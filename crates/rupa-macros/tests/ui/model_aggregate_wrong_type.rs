use rupa::prelude::*;

#[derive(Debug, Entity)]
#[entity(table = "users")]
pub struct User { #[id] id: i64, name: String }

#[derive(Model)]
#[model(entity = User)]
pub struct Users { #[count] users: Option<i64> }

fn main() {}
