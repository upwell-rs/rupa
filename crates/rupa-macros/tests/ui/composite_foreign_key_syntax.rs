use rupa::prelude::*;
#[derive(Entity)]
#[entity(table = "items")]
pub struct Item { #[id] stack: String, #[id] key: String }

#[derive(Entity)]
#[entity(table = "a", foreign_key(fields = (stack), references = Item, relation = item))]
pub struct One { #[id] id: i64, stack: String }

#[derive(Entity)]
#[entity(table = "b", foreign_key(fields = (stack, key), references = Item))]
pub struct Unnamed { #[id] id: i64, stack: String, key: String }

#[derive(Entity)]
#[entity(table = "c", foreign_key(fields = (stack, nope), references = Item, relation = item))]
pub struct Unknown { #[id] id: i64, stack: String, key: String }
fn main() {}
