//! `#[id]` on fields that are not the entity's key.
use rupa::prelude::*;

/// An order, keyed by one field.
#[derive(Entity)]
#[entity(table = "orders", insert)]
pub struct Order { #[id] pub id: i64, pub note: String }

/// `note` is not the key, so it cannot be marked `#[id]`.
#[derive(Model)]
#[model(entity = Order, update)]
pub struct ByNote { id: i64, #[id] note: String }

/// A line, keyed by two fields.
#[derive(Entity)]
#[entity(table = "lines", insert)]
pub struct Line { #[id] pub order_id: i64, #[id] pub line_no: i64, pub sku: String }

/// Only half of the composite key is marked.
#[derive(Model)]
#[model(entity = Line, update)]
pub struct HalfKey { #[id] order_id: i64, line_no: i64, sku: String }

fn main() {}
