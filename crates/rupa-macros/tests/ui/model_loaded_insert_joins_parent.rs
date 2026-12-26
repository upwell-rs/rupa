//! A list that inserts rows which insert what they join through the column the list fills.

use rupa::prelude::*;

#[derive(Entity)]
#[entity(table = "orders", insert)]
pub struct Order { #[id(generated)] id: i64, note: String }

#[derive(Entity)]
#[entity(table = "lines", insert)]
pub struct Line { #[id(generated)] id: i64, #[column(references = Order)] order_id: i64, sku: String }

#[derive(Entity)]
#[entity(table = "categories", insert)]
pub struct Category {
    #[id(generated)]
    id: i64,
    name: String,
    #[column(references = Category, relation = parent)]
    parent_id: Option<i64>,
}

#[derive(Model)]
#[model(entity = Order, insert)]
pub struct OrderNote { #[id] id: Option<i64>, note: String }

#[derive(Model)]
#[model(entity = Line, insert)]
pub struct LineEdit { #[id] id: Option<i64>, sku: String, #[inner_join(insert)] order: OrderNote }

#[derive(Model)]
#[model(entity = Order, insert)]
pub struct NewOrder {
    note: String,
    #[loaded(insert)]
    lines: Vec<LineEdit>,
}

#[derive(Model)]
#[model(entity = Category, insert, update)]
pub struct Above { #[id] id: Option<i64>, name: String }

#[derive(Model)]
#[model(entity = Category, insert, update)]
pub struct CategoryEdit {
    #[id]
    id: Option<i64>,
    name: String,
    #[left_join(via = Category::parent, insert, update)]
    parent: Option<Above>,
}

#[derive(Model)]
#[model(entity = Category, insert, update)]
pub struct Tree {
    #[id]
    id: Option<i64>,
    name: String,
    #[loaded(via = Category::parent, insert, update)]
    children: Vec<CategoryEdit>,
}

fn main() {}
