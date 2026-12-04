use rupa::prelude::*;

#[derive(Debug, Entity)]
#[entity(table = "users")]
pub struct User { #[id] id: i64, name: String }

#[derive(Debug, Entity)]
#[entity(table = "orders")]
pub struct Order {
    #[id] id: i64,
    #[column(references = User, relation = buyer)] buyer_id: i64,
    #[column(references = User, relation = seller)] seller_id: i64,
}

#[derive(Model)]
#[model(entity = Order)]
pub struct Sale { id: i64, #[inner_join] buyer: User }

fn main() {}
