//! Entity capabilities: which statements an entity's table supports, for
//! every caller.
//!
//! A capability is not a permission: there is no authorization here. It is
//! a property of the table, declared once and checked at compile time
//! wherever a statement is built. Most are granted by an option on the
//! entity attribute and implemented by the entity (or `table!` marker)
//! itself:
//!
//! | `#[entity(..)]` option | trait | allows |
//! |---|---|---|
//! | `get` | [`CanGet`] | `get::<E>(&id)`, `#[query(get)]` |
//! | `insert` | [`CanInsert`] | `insert::<E>()` with any `Insertable<E>` shape, upserts, `#[query(insert)]`, `#[query(upsert)]`; and `E` is an [`Insertable<E>`] shape for itself: whole rows |
//! | `update` | [`Updatable<E>`] for `E` | writing whole rows of `E` back by id: `update::<E>().one(&row)`, `#[query(update)]` |
//! | `update_columns` | [`CanUpdateColumns`] | `update::<E>().set(..)` / `.set_expr(..)`, an upsert's `do_update` / `do_update_set`, `#[query(upsert, update = ..)]` |
//! | `delete` | [`CanDelete`] | `delete::<E>()`: by id, by entity value or filtered; `#[query(delete)]` |
//!
//! The rest are brought by a separate value, a *write shape*: an input
//! struct or patch that says which columns a write sets. Each shape trait is
//! generic over the target relation `E` and implemented by the value that
//! takes part in the statement:
//!
//! | derive | trait | allows |
//! |---|---|---|
//! | `Insertable` + `#[insertable(entity = E)]` | [`Insertable<E>`] | inserting the struct's columns, with `CanInsert` on `E` |
//! | `Updatable` + `#[updatable(entity = E)]` | [`Updatable<E>`] | `update::<E>().one(&patch)` (keyed by its `#[id]` fields) or `.apply(&patch)`, `#[query(update)]` |
//!
//! The entity's own shapes come from its flags, not from these derives,
//! which refuse an entity: `insert` makes it an insert shape for itself
//! (generated columns skipped), `update` an update shape for itself (every
//! column but the id and generated ones, keyed by its id).
//!
//! A shape says what a write looks like. Inserting through any shape also
//! needs the entity's `insert` capability, so an append-only table filled by
//! triggers stays read-only to the application. Updating through a shape
//! needs only the shape: declaring it is the opt-in to the columns it
//! writes. An update shape's [`Keyed`] / [`NoKey`] key, checked by
//! [`RowKey`], says whether it targets one row or a filter.
//!
//! An entity with no options can be read with `select` and has no read-by-id
//! or write surface at all.
//!
//! These are *entity* capabilities. What a database dialect supports is the
//! separate [dialect capability](crate::dialect::Capability).
//!
//! ```ignore
//! #[derive(Entity)]
//! #[entity(table = "books", get, insert, delete)]
//! struct Book { #[id(generated)] id: i64, title: String }
//!
//! #[derive(Insertable)]
//! #[insertable(entity = Book)]
//! struct NewBook<'a> { title: &'a str }
//! ```

use crate::entity::{Entity, IdValues, Relation};
use crate::key::key_values;
use crate::value::Value;

/// Rows of the entity may be fetched by id: `get::<E>(&id)` and
/// `#[query(get)]`. Granted by `#[entity(get)]`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be fetched by id",
    label = "`{Self}` has no `get` capability",
    note = "add `get` to the entity's options: `#[entity(table = \"..\", get)]`"
)]
pub trait CanGet: Entity {}

/// The table may be inserted into from the application, through any
/// [`Insertable`] shape. Granted by `#[entity(insert)]`.
///
/// Without it, an `Insertable` shape for the entity does not make it
/// writable: an append-only table filled by triggers stays read-only.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be inserted into",
    label = "`{Self}` has no `insert` capability",
    note = "add `insert` to the entity's options: `#[entity(table = \"..\", insert)]`"
)]
pub trait CanInsert: Relation {}

/// Columns of the table may be set directly, without an [`Updatable`]
/// shape: `update::<E>().set(..)` and `.set_expr(..)`, and an upsert's
/// `do_update` / `do_update_set`. Granted by `#[entity(update_columns)]`.
#[diagnostic::on_unimplemented(
    message = "columns of `{Self}` cannot be set directly",
    label = "`{Self}` has no `update_columns` capability",
    note = "add `update_columns` to the entity's options: `#[entity(table = \"..\", update_columns)]`",
    note = "an update through an `Updatable` shape (`.one(..)`, `.apply(..)`) needs no capability"
)]
pub trait CanUpdateColumns: Relation {}

/// Rows of the table may be deleted: by id, by entity value, or by filter.
/// Granted by `#[entity(delete)]`.
#[diagnostic::on_unimplemented(
    message = "rows of `{Self}` cannot be deleted",
    label = "`{Self}` has no `delete` capability",
    note = "add `delete` to the entity's options: `#[entity(table = \"..\", delete)]`"
)]
pub trait CanDelete: Relation {}

/// A value that can be inserted as one row of `E`: an insert shape.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not an insert shape for `{E}`",
    note = "derive `Insertable` on an input struct with `#[insertable(entity = {E})]`, or add `insert` to `{E}`'s `#[entity(..)]` to insert whole rows"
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
    note = "derive `Updatable` on a patch struct with `#[updatable(entity = {E})]`, or add `update` to `{E}`'s `#[entity(..)]` to write whole rows back by id"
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
