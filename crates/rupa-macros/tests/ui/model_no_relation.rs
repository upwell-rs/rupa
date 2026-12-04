use rupa::prelude::*;

#[derive(Debug, Entity)]
#[entity(table = "users")]
pub struct User { #[id] id: i64, name: String }

#[derive(Debug, Entity)]
#[entity(table = "orders")]
pub struct Order { #[id] id: i64, #[column(references = User)] user_id: i64 }

#[derive(Model)]
#[model(entity = User)]
pub struct Buyer { id: i64, #[inner_join] order: Order }

fn main() {}
