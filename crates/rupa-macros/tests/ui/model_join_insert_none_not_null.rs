//! `insert` of an `Option` whose reference column can't be `NULL`.
use rupa::prelude::*;

#[path = "common/joined.rs"]
mod joined;

use joined::{CustomerEdit, Order};

/// An optional join on a column that must hold a key.
#[derive(Model)]
#[model(entity = Order, insert)]
pub struct Maybe {
    note: String,
    #[left_join(via = Order::customer, insert)]
    customer: Option<CustomerEdit>,
}

fn main() {}
