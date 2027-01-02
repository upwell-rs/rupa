//! A write option beside `on = ..`, which names no columns to fill.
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
pub struct After { note: String, #[inner_join(on = customer::id == customer_id, insert)] customer: CustomerEdit }

#[derive(Model)]
#[model(entity = Order, insert, update)]
pub struct Before { note: String, #[left_join(update, on = reviewer::id == reviewer_id)] reviewer: Option<CustomerEdit> }

fn main() {}
