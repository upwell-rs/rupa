use rupa::prelude::*;

#[derive(Entity)]
#[entity(table = "orders", insert)]
pub struct Order { #[id] pub id: i64, pub note: String }

/// `note` is a `String` column, which the model's `Option` does not match.
#[derive(Model)]
#[model(entity = Order, insert)]
pub struct Note { #[id] id: i64, note: Option<String> }

fn main() {}
