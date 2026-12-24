//! `update` on a model that holds nothing an update sets.
use rupa::prelude::*;

/// A line, keyed by two fields.
#[derive(Entity)]
#[entity(table = "lines", insert)]
pub struct Line { #[id] pub order_id: i64, #[id] pub line_no: i64, pub sku: String, #[column(generated)] pub added: i64 }

/// An update sets neither the key nor a generated column.
#[derive(Model)]
#[model(entity = Line, update)]
pub struct LineKey { #[id] order_id: i64, #[id] line_no: i64, added: i64 }

/// The same for a generic model, whether or not it is used.
#[derive(Model)]
#[model(entity = Line, update)]
pub struct AnyLineKey<N> { #[id] order_id: i64, #[id] line_no: N }

/// One column is enough.
#[derive(Model)]
#[model(entity = Line, update)]
pub struct Sku { #[id] order_id: i64, #[id] line_no: i64, sku: String }

fn main() {}
