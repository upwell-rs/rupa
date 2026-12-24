//! The traits of a model that can be written.

use crate::entity::Relation;
use crate::error::ResultError;
use crate::exec::graph::{Graph, Link, NodeId};
use crate::key::{KeyError, KeyWriter};

/// A model that can add itself to a graph as a new row of `E`, on its own
/// or under a parent. Generated code's; not public API.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` can't be inserted into `{E}`",
    label = "not a model that inserts `{E}` rows",
    note = "add `insert` to the model's options: `#[model(entity = {E}, insert)]`, or `insert(parent = column)` where the parent supplies a column",
    note = "a `#[loaded]` or joined field with write options holds a `#[derive(Model)]` of the rows, not an entity"
)]
pub trait NestedInsert<E: Relation> {
    /// Whether the model lacks columns that only a parent supplies:
    /// `insert(parent = ..)`.
    const NEEDS_PARENT: bool = false;

    /// Adds the model's row, and those nested in it, to `graph`. The
    /// columns of `links` take their values from there, not from the model.
    ///
    /// # Errors
    ///
    /// Why the model can't be written, whatever the database holds.
    fn insert_into(&self, graph: &mut Graph, links: &[Link]) -> Result<NodeId, ResultError>;
}

/// A model that has the key of its row of `E`: one with `#[id]` fields,
/// whether it is written itself or not. Generated code's; not public API.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` has no key of `{E}`",
    label = "can't tell which `{E}` row this is",
    note = "mark the fields that hold the key of `{E}` with `#[id]`",
    note = "a model with `#[group_by]` or aggregate fields has none: its rows are no rows of the table",
    note = "a `#[loaded]` or joined field with write options holds a `#[derive(Model)]` of the rows, not an entity"
)]
pub trait KeyedModel<E: Relation> {
    /// Whether an unset key can tell a new row from a stored one: every key
    /// field the database generates is an `Option`.
    const KEYS_MARK_NEW: bool = true;

    /// Writes the key, in `Relation::ID_COLUMNS` order.
    ///
    /// # Errors
    ///
    /// [`KeyError::Missing`] at the first field that is `None`, before any
    /// later one is written.
    fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError>;
}

/// A model that can add the update of the row of `E` its key names to a
/// graph, on its own or under a parent. Generated code's; not public API.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` can't update `{E}`",
    label = "not a model that updates `{E}` rows",
    note = "add `update` to the model's options and mark its key: `#[model(entity = {E}, update)]` and `#[id]`",
    note = "a `#[loaded]` or joined field with write options holds a `#[derive(Model)]` of the rows, not an entity"
)]
pub trait NestedUpdate<E: Relation> {
    /// Adds the update of the model's row, and what is nested in it, to
    /// `graph`. Only a row that has the values of `links` is updated; the
    /// model's own values of those columns are ignored.
    ///
    /// # Errors
    ///
    /// Why the model can't be written, whatever the database holds.
    fn update_in(&self, graph: &mut Graph, links: &[Link]) -> Result<NodeId, ResultError>;
}
