//! `delete` on a join: other rows may refer to the joined one.
use rupa::prelude::*;

#[path = "common/joined.rs"]
mod joined;

#[expect(unused_imports, reason = "a refused derive never names the order")]
use joined::{CustomerEdit, Order};

/// `delete` on an `#[inner_join]`.
#[derive(Model)]
#[model(entity = Order, insert, update)]
pub struct Inner { note: String, #[inner_join(via = Order::customer, delete)] customer: CustomerEdit }

/// `delete` beside the other options of a `#[left_join]`.
#[derive(Model)]
#[model(entity = Order, insert, update)]
pub struct Left { note: String, #[left_join(via = Order::reviewer, insert, update, delete)] reviewer: Option<CustomerEdit> }

fn main() {}
