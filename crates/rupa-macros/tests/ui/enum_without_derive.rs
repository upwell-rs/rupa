//! An enum as a field needs `EnumValue` to be a column of labels, or a mark
//! to be stored as JSON; the error names both.

use rupa::prelude::*;

/// An enum that is no column type.
#[derive(Debug, Clone, PartialEq)]
enum Status {
    New,
}

/// An order whose status is not declared a column.
#[derive(Entity)]
#[entity(table = "orders")]
struct Order {
    #[id]
    id: i64,
    status: Status,
}

fn main() {}
