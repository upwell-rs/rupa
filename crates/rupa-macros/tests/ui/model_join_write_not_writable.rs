//! A joined `insert` or `update` of a model, or of a table, that lacks it.
use rupa::prelude::*;

/// A table that takes new and changed rows.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "customers", insert, update)]
pub struct Customer { #[id(generated)] id: i64, name: String }

/// A table no row is added to.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "carriers", update)]
pub struct Carrier { #[id(generated)] id: i64, name: String }

/// An order, which refers to both.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "orders", insert, update)]
pub struct Order {
    #[id(generated)]
    id: i64,
    #[column(references = Customer)]
    customer_id: i64,
    #[column(references = Carrier)]
    carrier_id: i64,
    note: String,
}

/// A model that writes nothing.
#[derive(Model)]
#[model(entity = Customer)]
pub struct ReadCustomer { #[id] id: i64, name: String }

/// A model that only updates.
#[derive(Model)]
#[model(entity = Carrier, update)]
pub struct CarrierEdit { #[id] id: Option<i64>, name: String }

/// The joined model has no `insert`.
#[derive(Model)]
#[model(entity = Order, insert)]
pub struct NoInsert {
    note: String,
    carrier_id: i64,
    #[inner_join(via = Order::customer, insert)]
    customer: ReadCustomer,
}

/// The joined model has no `update`.
#[derive(Model)]
#[model(entity = Order, update)]
pub struct NoUpdate {
    #[id]
    id: Option<i64>,
    note: String,
    #[inner_join(via = Order::customer, update)]
    customer: ReadCustomer,
}

/// The joined table has no `insert`.
#[derive(Model)]
#[model(entity = Order, insert)]
pub struct NoCapability {
    note: String,
    customer_id: i64,
    #[inner_join(via = Order::carrier, insert)]
    carrier: CarrierEdit,
}

fn main() {}
