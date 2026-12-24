//! `insert().model(..)` of a model that doesn't insert on its own.
use rupa::prelude::*;

/// A line of an order.
#[derive(Entity)]
#[entity(table = "lines", insert)]
pub struct Line { #[id(generated)] pub id: i64, pub order_id: i64, pub sku: String }

/// Read only.
#[derive(Model)]
#[model(entity = Line)]
pub struct LineView { sku: String }

/// Inserted only under its order.
#[derive(Model)]
#[model(entity = Line, insert(parent = order_id))]
pub struct NewLine { sku: String }

fn main() {
    let _ = insert::<Line>().model(&LineView { sku: String::new() });
    let _ = insert::<Line>().model(&NewLine { sku: String::new() });
}
