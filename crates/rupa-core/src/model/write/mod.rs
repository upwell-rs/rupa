//! Writing models: what `#[derive(Model)]` implements for a model with
//! `insert` or `update`, so that `insert::<E>().model(&m)` and
//! `update::<E>().model(&m)` write it.
//!
//! A model adds the row it holds, and the rows nested in it, to a
//! [`Graph`](crate::exec::graph::Graph), which knows no model type and runs
//! them all or none.

mod traits;

pub use traits::{InsertModel, NestedInsert, UpdateModel};
