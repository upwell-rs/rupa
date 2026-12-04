use rupa::prelude::*;

#[derive(Debug, Entity)]
#[entity(table = "users")]
pub struct User { #[id] id: i64, name: String }

#[derive(Model)]
#[model(entity = User)]
pub struct Users { #[count] users: Option<i64> }

#[derive(Model)]
#[model(entity = User)]
pub struct Counted { #[group_by(name)] name: String, #[count(id)] users: i32 }

#[derive(Model)]
#[model(entity = User)]
pub struct Summed { #[group_by(name)] name: String, #[sum(id)] ids: i64 }

fn main() {}
