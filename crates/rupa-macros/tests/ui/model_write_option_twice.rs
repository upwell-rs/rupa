use rupa::prelude::*;

#[derive(Entity)]
#[entity(table = "orders", insert)]
pub struct Order { #[id(generated)] pub id: i64, pub note: Option<String> }

#[derive(Model)]
#[model(entity = Order, insert, insert)]
pub struct NewOrder { note: Option<String> }

fn main() {}
