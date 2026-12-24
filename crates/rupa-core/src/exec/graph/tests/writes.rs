//! The writes the tests execute.

use super::*;

/// Inserts an order with `lines` lines, and gives back its id.
pub(super) fn insert_order(lines: i32) -> Write<i64> {
    let lines = (0..lines).map(|number| Line { number, sku: "pen" });
    let order: Order = order(None, lines.collect());

    Write::new(Graph::inserting::<Orders, _>(&order), i64::from_key)
}

/// Updates the order `id`, and gives back nothing.
pub(super) fn update_order(id: Option<i64>) -> Write<()> {
    let order = order(id, Vec::new());

    Write::new(Graph::updating::<Orders, _>(&order), |_| Ok(()))
}
