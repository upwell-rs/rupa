use rupa::prelude::*;

#[derive(Entity)]
#[entity(table = "lines", insert)]
pub struct Line { #[id(generated)] pub id: i64, pub order_id: i64, pub sku: String }

/// `nope` is no column of `Line`.
#[derive(Model)]
#[model(entity = Line, insert(parent = nope))]
pub struct NewLine { order_id: i64, sku: String }

fn main() {}
