//! The entities and the model that the cases of joined writes share.

use rupa::prelude::*;

/// A customer, whom an order names twice.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "customers", insert, update, delete)]
pub struct Customer { #[id(generated)] pub id: i64, pub name: String }

/// An order, whose customer is required and whose reviewer is not.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "orders", insert, update, delete)]
pub struct Order {
    #[id(generated)]
    pub id: i64,
    #[column(references = Customer)]
    pub customer_id: i64,
    #[column(references = Customer)]
    pub reviewer_id: Option<i64>,
    pub note: String,
}

/// The model that writes a customer through a join.
#[derive(Model)]
#[model(entity = Customer, insert, update)]
pub struct CustomerEdit { #[id] pub id: Option<i64>, pub name: String }
