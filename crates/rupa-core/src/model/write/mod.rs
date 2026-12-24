//! Writing models: what `#[derive(Model)]` implements for a model with
//! `insert` or `update`, so that `insert::<E>().model(&m)` and
//! `update::<E>().model(&m)` write it.
//!
//! A model adds the row it holds, and the rows nested in it, to a
//! [`Graph`](crate::exec::graph::Graph), which knows no model type. A
//! [`Write`](crate::exec::Write) runs it: several statements in one
//! transaction, one statement without a transaction of its own.

mod traits;

pub use traits::{InsertModel, NestedInsert, UpdateModel};
