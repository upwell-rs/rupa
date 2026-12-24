//! The traits of a model that can be written.

use crate::entity::Relation;
use crate::error::ResultError;
use crate::exec::graph::{Graph, Link, NodeId};

/// A model that can be inserted as a row of `E` with every nested row that
/// opted in: what `insert::<E>().model(&m)` takes. `#[derive(Model)]` with
/// `#[model(entity = E, insert)]` implements it.
///
/// A model declared `insert(parent = ..)` lacks columns only a parent has,
/// so it is no `InsertModel`: it is inserted nested in its parent's model.
#[diagnostic::on_unimplemented(
    message = "`{Self}` can't be inserted into `{E}` as a model",
    label = "not a model that inserts `{E}` rows on its own",
    note = "add `insert` to the model's options: `#[model(entity = {E}, insert)]`",
    note = "a model with `insert(parent = ..)` is inserted only as a `#[loaded(insert)]` field of its parent's model"
)]
pub trait InsertModel<E: Relation>: NestedInsert<E> {}

/// A model that can add itself to a graph as a new row of `E`, on its own
/// or under a parent. Generated code's; not public API.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` can't be inserted into `{E}`",
    label = "not a model that inserts `{E}` rows",
    note = "add `insert` to the model's options: `#[model(entity = {E}, insert)]`, or `insert(parent = column)` where the parent supplies a column"
)]
pub trait NestedInsert<E: Relation> {
    /// Adds the model's row, and those nested in it, to `graph`. The
    /// columns of `links` take their values from there, not from the model.
    ///
    /// # Errors
    ///
    /// Why the model can't be written, whatever the database holds.
    fn insert_into(&self, graph: &mut Graph, links: &[Link]) -> Result<NodeId, ResultError>;
}

/// A model that can update the row of `E` its key names, with every nested
/// row that opted in: what `update::<E>().model(&m)` takes.
/// `#[derive(Model)]` with `#[model(entity = E, update)]` implements it.
#[diagnostic::on_unimplemented(
    message = "`{Self}` can't update `{E}` as a model",
    label = "not a model that updates `{E}` rows",
    note = "add `update` to the model's options and mark its key: `#[model(entity = {E}, update)]` and `#[id]`"
)]
pub trait UpdateModel<E: Relation> {
    /// Adds the update of the model's row, and what is nested in it, to
    /// `graph`. Only a row that has the values of `links` is updated; the
    /// model's own values of those columns are ignored. Generated code's;
    /// not public API.
    ///
    /// # Errors
    ///
    /// Why the model can't be written, whatever the database holds.
    #[doc(hidden)]
    fn update_in(&self, graph: &mut Graph, links: &[Link]) -> Result<NodeId, ResultError>;
}
