//! Tables with enum columns: of a PostgreSQL type in another schema, of text,
//! and of domains over both. The names and labels hold capitals, spaces and
//! quotes, so one that is not quoted fails.

use rupa::prelude::*;

/// The state of an order: a type outside the tables' schema and outside the
/// search path. Its labels are not in the order of their text.
#[derive(EnumValue, Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[enum_value(
    schema = "Order Types",
    name = "order \"status\"",
    rename_all = "kebab-case"
)]
pub enum Status {
    New,
    InProgress,
    #[enum_value(rename = "On Hold")]
    Paused,
    #[enum_value(rename = "it's \"done\"")]
    Done,
}

impl Status {
    /// Every status, as declared.
    pub const ALL: [Self; 4] = [Self::New, Self::InProgress, Self::Paused, Self::Done];
}

/// [`Status`] as an earlier version of an application knew it.
#[derive(EnumValue, Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[enum_value(schema = "Order Types", name = "order \"status\"")]
pub enum EarlierStatus {
    #[enum_value(rename = "new")]
    New,
}

/// An enum without a PostgreSQL type, stored as text there.
#[derive(EnumValue, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Size {
    Small,
    ExtraLarge,
}

/// An order, with a required, a nullable and a text enum.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "orders",
    schema = "conformance",
    get,
    insert,
    update,
    update_columns
)]
pub struct Order {
    #[id]
    pub id: i64,
    pub status: Status,
    pub previous: Option<Status>,
    pub size: Size,
}

/// The table of [`Order`], read by an application without its later
/// statuses.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "orders", schema = "conformance", get)]
pub struct EarlierOrder {
    #[id]
    pub id: i64,
    pub status: EarlierStatus,
}

/// A note per status: an enum id.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "status_notes",
    schema = "conformance",
    unique_keys(),
    get,
    insert,
    update,
    update_columns,
    delete
)]
pub struct StatusNote {
    #[id]
    pub status: Status,
    pub note: String,
    pub size: Option<Size>,
}

/// Columns whose PostgreSQL types are domains: over the enum, over a domain
/// over it, over text and over an integer.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "domain_orders",
    schema = "conformance",
    get,
    insert,
    update,
    update_columns
)]
pub struct DomainOrder {
    #[id]
    pub id: i64,
    pub status: Status,
    pub previous: Option<Status>,
    pub size: Size,
    pub note: String,
    pub quantity: i32,
}

/// An order per status, each but the first with the one before it.
pub fn orders() -> Vec<Order> {
    let mut previous = None;

    Status::ALL
        .into_iter()
        .zip(1..)
        .map(|(status, id)| Order {
            id,
            status,
            previous: previous.replace(status),
            size: if id % 2 == 0 {
                Size::ExtraLarge
            } else {
                Size::Small
            },
        })
        .collect()
}

/// The rows of [`orders`] in the table of domains.
pub fn domain_orders() -> Vec<DomainOrder> {
    orders()
        .into_iter()
        .zip(10..)
        .map(|(order, quantity)| DomainOrder {
            id: order.id,
            status: order.status,
            previous: order.previous,
            size: order.size,
            note: format!("order {}", order.id),
            quantity,
        })
        .collect()
}
