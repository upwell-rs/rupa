use rupa::prelude::*;
#[derive(Entity)]
#[entity(table = "items")]
pub struct Item { #[id] stack: String, #[id] key: String }

/// One column cannot hold a composite key.
#[derive(Entity)]
#[entity(table = "single")]
pub struct Single { #[id] id: i64, #[column(references = Item)] item: String }

/// The parts are in the wrong order.
#[derive(Entity)]
#[entity(table = "swapped", foreign_key(fields = (key, stack), references = Item, relation = item))]
pub struct Swapped { #[id] id: i64, stack: String, key: i64 }

/// Too many parts.
#[derive(Entity)]
#[entity(table = "wide", foreign_key(fields = (a, b, c), references = Item, relation = item))]
pub struct Wide { #[id] id: i64, a: String, b: String, c: String }
fn main() {}
