//! Write shapes: the values that say which columns a write sets.
//!
//! Each trait is generic over the target relation `E` and implemented by the
//! *value* that takes part in the operation:
//!
//! - `NewUser: Insertable<User>` is a typed input struct with the columns an
//!   insert sets; `User: Insertable<User>` inserts the whole row.
//! - `UserPatch: Updatable<User>` is a partial update; `User: Updatable<User>`
//!   writes the whole row back by id.
//!
//! A shape says only what a write looks like. Whether the table may be
//! written at all is a [table permission](crate::permission): inserting
//! through any shape also needs [`CanInsert`](crate::permission::CanInsert)
//! on `E`. Updating through a shape needs only the shape.

use crate::entity::{Entity, IdValues, Relation};
use crate::key::key_values;
use crate::value::Value;

/// A value that can be inserted as one row of `E`: an insert shape.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not an insert shape for `{E}`",
    note = "derive `Insertable` on an input struct with `#[insertable(entity = {E})]`, or on `{E}` to insert whole rows"
)]
pub trait Insertable<E: Relation> {
    /// Column names and values to write. The same type always yields the
    /// same columns, in the same order.
    fn insert_values(&self) -> Vec<(&'static str, Value)>;
}

/// Marker for update values that do not identify a row; they apply to the
/// rows matched by an explicit filter instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoKey;

/// The id of the row an update value targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keyed<I>(pub I);

/// A key that identifies one row: [`Keyed`], but not [`NoKey`].
#[diagnostic::on_unimplemented(
    message = "this update value does not identify a row (its key is `{Self}`)",
    note = "give the patch struct an `#[id]` field, or use `.apply(&value).filter(..)` to update the rows a filter matches"
)]
pub trait RowKey {
    /// The values of the key columns, in `Relation::ID_COLUMNS` order.
    fn key_values(&self) -> Vec<Value>;
}

impl<I: IdValues> RowKey for Keyed<I> {
    fn key_values(&self) -> Vec<Value> {
        self.0.id_values()
    }
}

/// A value that describes an update to rows of `E`: an update shape.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not an update shape for `{E}`",
    note = "derive `Updatable` on a patch struct with `#[updatable(entity = {E})]`, or on `{E}` to write whole rows back by id"
)]
pub trait Updatable<E: Relation> {
    /// [`Keyed`] over the entity's id type (`Keyed<<E as Entity>::Id>`) when
    /// the value identifies its row (update by id), [`NoKey`] when it must
    /// be combined with a filter.
    type Key;

    /// The row this value targets, or [`NoKey`].
    fn key(&self) -> Self::Key;

    /// Columns to set. Fields a patch leaves as `None` are omitted.
    fn update_values(&self) -> Vec<(&'static str, Value)>;
}

/// Convenience for hand-written impls: the id values of an entity, one per
/// id column, written from its borrowed id ([`Entity::id`]).
///
/// # Panics
///
/// When `E`'s [`Entity::IdRef`] breaks its contract: it refuses the entity's
/// own id, or writes another number of values than `E` has id columns. The
/// derive's never does.
pub fn key_of<E: Entity>(entity: &E) -> Vec<Value> {
    key_values(&entity.id(), E::ID_COLUMNS.len())
        .expect("an entity's own id is a key of its id type, with one value per id column")
}
