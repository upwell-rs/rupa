//! The entities the model write cases save: a cart and the rows under it.

use rupa::prelude::*;

use super::Item;

/// A cart, whose id the database generates.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "carts",
    schema = "conformance",
    insert,
    update_columns,
    delete
)]
pub struct Cart {
    #[id(generated)]
    pub id: i64,
    pub note: String,
}

/// A line of a [`Cart`], one of each stock unit, and the item it sells if
/// that is known.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "cart_lines",
    schema = "conformance",
    unique_keys("cart_lines_sku" = (cart_id, sku)),
    insert,
    update_columns,
    delete
)]
pub struct CartLine {
    #[id(generated)]
    pub id: i64,
    #[column(references = Cart)]
    pub cart_id: i64,
    pub sku: String,
    pub qty: i32,
    #[column(references = Item)]
    pub item_id: Option<i64>,
}

/// A mark on a [`CartLine`]: the second level under a cart.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "cart_marks",
    schema = "conformance",
    insert,
    update_columns,
    delete
)]
pub struct CartMark {
    #[id(generated)]
    pub id: i64,
    #[column(references = CartLine)]
    pub line_id: i64,
    pub label: String,
}

/// A row keyed by its cart and a slot the application supplies.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "cart_slots",
    schema = "conformance",
    insert,
    update_columns,
    delete
)]
pub struct CartSlot {
    #[id]
    #[column(references = Cart)]
    pub cart_id: i64,
    #[id]
    pub slot: i32,
    pub name: String,
}

/// A row keyed by its cart and two parts the application supplies.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "cart_options",
    schema = "conformance",
    insert,
    update_columns,
    delete
)]
pub struct CartOption {
    #[id]
    #[column(references = Cart)]
    pub cart_id: i64,
    #[id]
    pub kind: String,
    #[id]
    pub code: String,
    pub amount: i32,
}

/// A code of a [`Cart`], keyed by itself alone: no two carts hold one.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "cart_codes",
    schema = "conformance",
    insert,
    update_columns,
    delete
)]
pub struct CartCode {
    #[id]
    pub code: String,
    #[column(references = Cart)]
    pub cart_id: i64,
    pub amount: i32,
}
