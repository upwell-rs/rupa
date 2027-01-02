//! A write option beside `on = ..`, which names no columns to fill.
use rupa::prelude::*;

#[path = "common/joined.rs"]
mod joined;

#[expect(unused_imports, reason = "a refused derive never names the order")]
use joined::{CustomerEdit, Order};

/// `insert` after the condition.
#[derive(Model)]
#[model(entity = Order, insert, update)]
pub struct After { note: String, #[inner_join(on = customer::id == customer_id, insert)] customer: CustomerEdit }

/// `update` before the condition.
#[derive(Model)]
#[model(entity = Order, insert, update)]
pub struct Before { note: String, #[left_join(update, on = reviewer::id == reviewer_id)] reviewer: Option<CustomerEdit> }

fn main() {}
