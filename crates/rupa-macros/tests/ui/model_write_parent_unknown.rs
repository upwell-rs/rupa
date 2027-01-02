//! `insert(parent = ..)` with a column the table lacks, or without one it needs.
use rupa::prelude::*;

/// A line of an order.
#[derive(Entity)]
#[entity(table = "lines", insert)]
pub struct Line { #[id(generated)] pub id: i64, pub order_id: i64, pub sku: String }

/// `nope` is no column of `Line`.
#[derive(Model)]
#[model(entity = Line, insert(parent = nope))]
pub struct NewLine { order_id: i64, sku: String }

/// Each column of a list is looked up.
#[derive(Model)]
#[model(entity = Line, insert(parent = (order_id, missing)))]
pub struct NewSku { sku: String }

/// The columns of a list leave `sku` to the model, which lacks it.
#[derive(Model)]
#[model(entity = Line, insert(parent = (id, order_id)))]
pub struct NoSku { #[id] id: Option<i64> }

fn main() {}
