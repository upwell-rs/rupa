//! What a method that writes a model with nested rows can't return.
use rupa::DatabaseError;
use rupa::prelude::*;

/// A customer.
#[derive(Debug, Entity)]
#[entity(table = "customers", insert)]
pub struct Customer { #[id(generated)] id: i64, name: String }

/// An order of a customer.
#[derive(Debug, Entity)]
#[entity(table = "orders", insert)]
pub struct Order { #[id(generated)] id: i64, #[column(references = Customer)] customer_id: i64 }

/// A customer written with its order.
#[derive(Model)]
#[model(entity = Customer, insert, update)]
pub struct CustomerEdit { #[id] id: Option<i64>, name: String }

/// An order written with its customer.
#[derive(Model)]
#[model(entity = Order, insert, update)]
pub struct OrderEdit { #[id] id: Option<i64>, #[inner_join(insert, update)] customer: CustomerEdit }

/// Orders with results their writes can't give.
#[repository]
pub trait Orders {
    #[query(insert)]
    fn wrong_id(&self, order: &OrderEdit) -> Result<String, DatabaseError>;

    #[query(insert)]
    fn wrong_ids(&self, orders: &[OrderEdit]) -> Result<Vec<String>, DatabaseError>;

    #[query(insert, returning)]
    fn row(&self, order: &OrderEdit) -> Result<Order, DatabaseError>;

    #[query(insert, returning)]
    fn rows(&self, orders: &[OrderEdit]) -> Result<Vec<Order>, DatabaseError>;

    #[query(update, returning)]
    fn updated_row(&self, order: &OrderEdit) -> Result<Order, DatabaseError>;

    #[query(update)]
    fn updated(&self, order: &OrderEdit) -> Result<u64, DatabaseError>;
}

/// An insert that reads back, declared as a count.
#[repository]
pub trait Counted {
    #[query(insert, returning)]
    fn counted(&self, order: &OrderEdit) -> Result<u64, DatabaseError>;
}

/// An insert that reads back, declared as a flag.
#[repository]
pub trait Flagged {
    #[query(insert, returning)]
    fn flagged(&self, order: &OrderEdit) -> Result<bool, DatabaseError>;
}

/// An update that reads back, declared as nothing.
#[repository]
pub trait Unread {
    #[query(update, returning)]
    fn unread(&self, order: &OrderEdit) -> Result<(), DatabaseError>;
}
fn main() {}
