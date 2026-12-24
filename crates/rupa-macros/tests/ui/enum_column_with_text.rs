//! An enum column takes its own enum only: not text, not another enum, and
//! its expressions do not go into a text column.

use rupa::prelude::*;

/// The state of an order.
#[derive(EnumValue)]
enum Status {
    New,
}

/// Another enum with the same label.
#[derive(EnumValue)]
enum Other {
    New,
}

/// An order with an enum and a text column.
#[derive(Entity)]
#[entity(table = "orders", update_columns)]
struct Order {
    #[id]
    id: i64,
    status: Status,
    note: String,
}

fn main() {
    let _ = Order::STATUS.eq("New");
    let _ = Order::STATUS.eq(Other::New);
    let _ = update::<Order>().set(Order::STATUS, "New");
    let _ = update::<Order>().set_expr(Order::NOTE, Order::STATUS);
    let _ = update::<Order>().set_expr(Order::STATUS, Order::NOTE);
}
