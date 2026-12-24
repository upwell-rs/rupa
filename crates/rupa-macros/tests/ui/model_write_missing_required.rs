//! `insert` on a model without a required column.
use rupa::prelude::*;

/// An order, whose customer an insert must give.
#[derive(Entity)]
#[entity(table = "orders", insert)]
pub struct Order { #[id(generated)] pub id: i64, pub customer: String, pub note: Option<String> }

/// `customer` is required and the model does not hold it.
#[derive(Model)]
#[model(entity = Order, insert)]
pub struct NewOrder { note: Option<String> }

fn main() {}
