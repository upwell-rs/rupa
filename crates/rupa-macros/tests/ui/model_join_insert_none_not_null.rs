//! `insert` of an `Option` whose reference column can't be `NULL`.
use rupa::prelude::*;

#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "customers", insert, update, delete)]
pub struct Customer { #[id(generated)] id: i64, name: String }

#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "orders", insert, update, delete)]
pub struct Order {
    #[id(generated)]
    id: i64,
    #[column(references = Customer)]
    customer_id: i64,
    #[column(references = Customer)]
    reviewer_id: Option<i64>,
    note: String,
}

#[derive(Model)]
#[model(entity = Customer, insert, update)]
pub struct CustomerEdit { #[id] id: Option<i64>, name: String }

#[derive(Model)]
#[model(entity = Order, insert)]
pub struct Maybe {
    note: String,
    #[left_join(via = Order::customer, insert)]
    customer: Option<CustomerEdit>,
}

fn main() {}
