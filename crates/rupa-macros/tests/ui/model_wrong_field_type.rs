use rupa::prelude::*;

#[derive(Debug, Entity)]
#[entity(table = "users")]
pub struct User { #[id] id: i64, name: String }

#[derive(Model)]
#[model(entity = User)]
pub struct Brief { id: i64, name: i32 }

#[derive(Model)]
#[model(entity = User)]
pub struct Key { #[group_by(name)] name: i64, #[count] users: i64 }

fn main() {}
