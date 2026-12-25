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
    #[column(references = CartBuyer)]
    pub buyer_id: Option<i64>,
}

/// Where a [`CartBuyer`] lives.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "cart_addresses",
    schema = "conformance",
    insert,
    update_columns,
    delete
)]
pub struct CartAddress {
    #[id(generated)]
    pub id: i64,
    pub city: String,
}

/// Who a [`CartOrder`] refers to.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "cart_buyers",
    schema = "conformance",
    insert,
    update_columns,
    delete
)]
pub struct CartBuyer {
    #[id(generated)]
    pub id: i64,
    pub name: String,
    #[column(references = CartAddress)]
    pub address_id: Option<i64>,
}

/// A row that refers to others: always a buyer, and maybe a payer and a
/// [`CartSlot`].
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "cart_orders",
    schema = "conformance",
    foreign_key(fields = (seat_cart, seat_slot), references = CartSlot, relation = seat),
    insert,
    update_columns,
    delete
)]
pub struct CartOrder {
    #[id(generated)]
    pub id: i64,
    pub note: String,
    #[column(references = CartBuyer, relation = buyer)]
    pub buyer_id: i64,
    #[column(references = CartBuyer, relation = payer)]
    pub payer_id: Option<i64>,
    pub seat_cart: Option<i64>,
    pub seat_slot: Option<i32>,
}

/// A row of a table that joins itself: under one category, and pinning
/// another.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "cart_categories",
    schema = "conformance",
    insert,
    update_columns,
    delete
)]
pub struct CartCategory {
    #[id(generated)]
    pub id: i64,
    pub name: String,
    #[column(references = CartCategory, relation = parent)]
    pub parent_id: Option<i64>,
    #[column(references = CartCategory, relation = pinned)]
    pub pinned_id: Option<i64>,
}
