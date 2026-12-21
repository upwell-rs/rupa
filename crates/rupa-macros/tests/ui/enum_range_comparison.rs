//! An enum column compares for equality only: engines order enums
//! differently, so range comparisons and `min`/`max` don't compile.

use rupa::prelude::*;

/// The state of an order.
#[derive(EnumValue)]
enum Status {
    New,
    Done,
}

/// An order with an enum column.
#[derive(Entity)]
#[entity(table = "orders")]
struct Order {
    #[id]
    id: i64,
    status: Status,
}

fn main() {
    let _ = Order::STATUS.eq(Status::New);
    let _ = Order::STATUS.in_([Status::New, Status::Done]);
    let _ = Order::STATUS.lt(Status::Done);
    let _ = Order::STATUS.ge(Status::New);
    let _ = rupa::max(Order::STATUS);
}
