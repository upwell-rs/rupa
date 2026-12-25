//! A list that only updates rows which insert what they join through the
//! column that refers to their parent.
use rupa::prelude::*;

#[derive(Entity)]
#[entity(table = "orders", insert)]
pub struct Order { #[id(generated)] id: i64, note: String }

#[derive(Entity)]
#[entity(table = "lines", insert)]
pub struct Line { #[id(generated)] id: i64, #[column(references = Order)] order_id: i64, sku: String }

#[derive(Model)]
#[model(entity = Order, insert)]
pub struct OrderNote { #[id] id: Option<i64>, note: String }

#[derive(Model)]
#[model(entity = Line, update)]
pub struct LineEdit { #[id] id: Option<i64>, sku: String, #[inner_join(insert)] order: OrderNote }

#[derive(Model)]
#[model(entity = Order, update)]
pub struct OrderEdit {
    #[id]
    id: Option<i64>,
    note: String,
    #[loaded(update)]
    lines: Vec<LineEdit>,
}

fn main() {}
