//! `delete` on a join: other rows may refer to the joined one.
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
#[model(entity = Order, insert, update)]
pub struct Inner { note: String, #[inner_join(via = Order::customer, delete)] customer: CustomerEdit }

#[derive(Model)]
#[model(entity = Order, insert, update)]
pub struct Left { note: String, #[left_join(via = Order::reviewer, insert, update, delete)] reviewer: Option<CustomerEdit> }

fn main() {}
