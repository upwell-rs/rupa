//! A write option of a join given twice, or with a value.
use rupa::prelude::*;

#[path = "common/joined.rs"]
mod joined;

#[expect(unused_imports, reason = "a refused derive never names the order")]
use joined::{CustomerEdit, Order};

/// `insert` given twice.
#[derive(Model)]
#[model(entity = Order, insert, update)]
pub struct InsertTwice { note: String, #[inner_join(insert, via = Order::customer, insert)] customer: CustomerEdit }

/// `update` given twice.
#[derive(Model)]
#[model(entity = Order, insert, update)]
pub struct UpdateTwice { note: String, #[left_join(via = Order::reviewer, update, update)] reviewer: Option<CustomerEdit> }

/// `insert` with a value.
#[derive(Model)]
#[model(entity = Order, insert, update)]
pub struct InsertValue { note: String, #[inner_join(via = Order::customer, insert = true)] customer: CustomerEdit }

/// `update` with a list.
#[derive(Model)]
#[model(entity = Order, insert, update)]
pub struct UpdateList { note: String, #[left_join(via = Order::reviewer, update(note))] reviewer: Option<CustomerEdit> }

/// An option that is none of them.
#[derive(Model)]
#[model(entity = Order, insert, update)]
pub struct Unknown { note: String, #[inner_join(via = Order::customer, upsert)] customer: CustomerEdit }

fn main() {}
