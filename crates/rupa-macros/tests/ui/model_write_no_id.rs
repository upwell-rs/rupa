//! `update` on a model without a key.
use rupa::prelude::*;

/// An order with a note.
#[derive(Entity)]
#[entity(table = "orders", insert)]
pub struct Order { #[id] pub id: i64, pub note: Option<String> }

/// `update` writes the row its key names, and no field is marked as the key.
#[derive(Model)]
#[model(entity = Order, update)]
pub struct NoKey { note: Option<String> }

fn main() {}
