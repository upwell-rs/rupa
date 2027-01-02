//! A write option of a join that the model's own options never run.
use rupa::prelude::*;

#[path = "common/joined.rs"]
mod joined;

#[expect(unused_imports, reason = "a refused derive never names the order")]
use joined::{CustomerEdit, Order};

/// `insert` on a model that writes nothing.
#[derive(Model)]
#[model(entity = Order)]
pub struct ReadOnly { note: String, #[inner_join(via = Order::customer, insert)] customer: CustomerEdit }

/// `update` on a model that only inserts.
#[derive(Model)]
#[model(entity = Order, insert)]
pub struct NoUpdate { note: String, #[left_join(via = Order::reviewer, insert, update)] reviewer: Option<CustomerEdit> }

fn main() {}
