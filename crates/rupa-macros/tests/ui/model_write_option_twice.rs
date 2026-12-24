//! A write option given twice.
use rupa::prelude::*;

/// An order with a note.
#[derive(Entity)]
#[entity(table = "orders", insert)]
pub struct Order { #[id(generated)] pub id: i64, pub note: Option<String> }

/// `insert` is given twice.
#[derive(Model)]
#[model(entity = Order, insert, insert)]
pub struct NewOrder { note: Option<String> }

fn main() {}
