//! `insert` on a model whose rows are groups.
use rupa::prelude::*;

/// An order of a customer.
#[derive(Entity)]
#[entity(table = "orders", insert)]
pub struct Order { #[id] pub id: i64, pub customer: String }

/// The rows of this model are the groups of the orders, not orders.
#[derive(Model)]
#[model(entity = Order, insert)]
pub struct OrderCount { #[count] orders: Option<i64> }

fn main() {}
