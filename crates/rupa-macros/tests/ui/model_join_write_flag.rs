//! A write option of a join given twice, or with a value.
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
pub struct InsertTwice { note: String, #[inner_join(insert, via = Order::customer, insert)] customer: CustomerEdit }

#[derive(Model)]
#[model(entity = Order, insert, update)]
pub struct UpdateTwice { note: String, #[left_join(via = Order::reviewer, update, update)] reviewer: Option<CustomerEdit> }

#[derive(Model)]
#[model(entity = Order, insert, update)]
pub struct InsertValue { note: String, #[inner_join(via = Order::customer, insert = true)] customer: CustomerEdit }

#[derive(Model)]
#[model(entity = Order, insert, update)]
pub struct UpdateList { note: String, #[left_join(via = Order::reviewer, update(note))] reviewer: Option<CustomerEdit> }

#[derive(Model)]
#[model(entity = Order, insert, update)]
pub struct Unknown { note: String, #[inner_join(via = Order::customer, upsert)] customer: CustomerEdit }

fn main() {}
