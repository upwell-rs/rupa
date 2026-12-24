//! A column of the model's own table, named through another path.
use rupa::prelude::*;

mod models {
    //! The entity, reached by a longer path.
    use rupa::prelude::*;

    /// An order with a tag and a note.
    #[derive(Entity)]
    #[entity(table = "orders", insert)]
    pub struct Order { #[id] pub id: i64, pub tag: Option<String>, pub note: Option<String> }
}

use models::Order;

type Purchase = Order;

/// `Purchase` is the base under another name.
#[derive(Model)]
#[model(entity = Order, insert, update)]
pub struct ByAlias { #[id] id: i64, tag: Option<String>, #[from(Purchase::note)] note: Option<String> }

/// `models::Order` is the base by a longer path.
#[derive(Model)]
#[model(entity = Order, update)]
pub struct ByPath<K> { #[id] id: K, tag: Option<String>, #[from(models::Order::note)] note: Option<String> }

/// `source = 0` is the base, whatever the path.
#[derive(Model)]
#[model(entity = Order, insert)]
pub struct BySource { id: i64, #[from(Purchase::note, source = 0)] note: Option<String> }

/// A model that is only read may name its table by any path.
#[derive(Model)]
#[model(entity = Order)]
pub struct ReadOnly { #[from(Purchase::note)] note: Option<String> }

fn main() {}
