//! A write option of a join that the model's own options never run.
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
#[model(entity = Order)]
pub struct ReadOnly { note: String, #[inner_join(via = Order::customer, insert)] customer: CustomerEdit }

#[derive(Model)]
#[model(entity = Order, update)]
pub struct NoInsert { #[id] id: Option<i64>, note: String, #[inner_join(via = Order::customer, update, insert)] customer: CustomerEdit }

#[derive(Model)]
#[model(entity = Order, insert)]
pub struct NoUpdate { note: String, #[left_join(via = Order::reviewer, insert, update)] reviewer: Option<CustomerEdit> }

fn main() {}
