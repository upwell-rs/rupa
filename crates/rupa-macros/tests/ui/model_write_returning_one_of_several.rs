//! `.returning_one()` is about one row, so several models with nested rows
//! don't have it.
use rupa::prelude::*;

/// A cart.
#[derive(Entity)]
#[entity(table = "carts", insert)]
pub struct Cart { #[id(generated)] id: i64, note: String }

/// A line of a cart.
#[derive(Entity)]
#[entity(table = "lines", insert)]
pub struct Line { #[id(generated)] id: i64, #[column(references = Cart)] cart_id: i64, sku: String }

/// A line to insert with its cart.
#[derive(Model)]
#[model(entity = Line, insert(parent = cart_id))]
pub struct NewLine { sku: String }

/// A cart to insert with its lines.
#[derive(Model)]
#[model(entity = Cart, insert)]
pub struct NewCart {
    note: String,
    #[loaded(insert)]
    lines: Vec<NewLine>,
}

fn main() {
    let carts: Vec<NewCart> = Vec::new();
    let _ = insert().values(&carts).returning_one();
}
