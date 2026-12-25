//! A joined `insert` of a model that is only inserted under a parent.
use rupa::prelude::*;

#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "customers", insert)]
pub struct Customer { #[id(generated)] id: i64, region: String, name: String }

#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "orders", insert)]
pub struct Order { #[id(generated)] id: i64, #[column(references = Customer)] customer_id: i64, note: String }

#[derive(Model)]
#[model(entity = Customer, insert(parent = region))]
pub struct Regional { name: String }

#[derive(Model)]
#[model(entity = Customer, insert(parent = region))]
pub struct Existing { #[id] id: Option<i64>, name: String }

#[derive(Model)]
#[model(entity = Order, insert)]
pub struct NewOrder {
    note: String,
    #[inner_join(via = Order::customer, insert)]
    customer: Regional,
}

#[derive(Model)]
#[model(entity = Order, update)]
pub struct Resold {
    #[id]
    id: i64,
    #[inner_join(via = Order::customer, insert)]
    customer: Existing,
}

fn main() {}
