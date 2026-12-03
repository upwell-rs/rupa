//! Table permissions: what the application may do to a table at all.
//!
//! A permission is a property of the table, granted by an option on the
//! entity attribute and implemented by the entity (or `table!` marker)
//! itself. Write *shapes*, the values that say which columns a write sets,
//! are the separate [`Insertable`](crate::Insertable) and
//! [`Updatable`](crate::Updatable) traits.
//!
//! | `#[entity(..)]` option | trait | allows |
//! |---|---|---|
//! | `get` | [`CanGet`] | `get::<E>(&id)`, `#[query(get)]` |
//! | `insert` | [`CanInsert`] | `insert::<E>()` with any `Insertable<E>` shape, upserts, `#[query(insert)]`, `#[query(upsert)]` |
//! | `update_columns` | [`CanUpdateColumns`] | `update::<E>().set(..)` / `.set_expr(..)`, an upsert's `do_update` / `do_update_set`, `#[query(upsert, update = ..)]` |
//! | `delete` | [`CanDelete`] | `delete::<E>()`: by id, by entity value or filtered; `#[query(delete)]` |
//!
//! Updating through an `Updatable<E>` shape (`update::<E>().one(&patch)` or
//! `.apply(&patch)`, `#[query(update)]`) needs only the shape: declaring the
//! shape is the opt-in to the columns it writes.
//!
//! An entity with no options can be read with `select` and has no read-by-id
//! or write surface at all.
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

use crate::entity::{Entity, Relation};

/// Rows of the entity may be fetched by id: `get::<E>(&id)` and
/// `#[query(get)]`. Granted by `#[entity(get)]`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be fetched by id",
    label = "`{Self}` has no `get` permission",
    note = "add `get` to the entity's options: `#[entity(table = \"..\", get)]`"
)]
pub trait CanGet: Entity {}

/// The table may be inserted into from the application, through any
/// [`Insertable`](crate::Insertable) shape. Granted by `#[entity(insert)]`.
///
/// Without it, an `Insertable` shape for the entity does not make it
/// writable: an append-only table filled by triggers stays read-only.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be inserted into",
    label = "`{Self}` has no `insert` permission",
    note = "add `insert` to the entity's options: `#[entity(table = \"..\", insert)]`"
)]
pub trait CanInsert: Relation {}

/// Columns of the table may be set directly, without an
/// [`Updatable`](crate::Updatable) shape: `update::<E>().set(..)` and
/// `.set_expr(..)`, and an upsert's `do_update` / `do_update_set`. Granted
/// by `#[entity(update_columns)]`.
#[diagnostic::on_unimplemented(
    message = "columns of `{Self}` cannot be set directly",
    label = "`{Self}` has no `update_columns` permission",
    note = "add `update_columns` to the entity's options: `#[entity(table = \"..\", update_columns)]`",
    note = "an update through an `Updatable` shape (`.one(..)`, `.apply(..)`) needs no permission"
)]
pub trait CanUpdateColumns: Relation {}

/// Rows of the table may be deleted: by id, by entity value, or by filter.
/// Granted by `#[entity(delete)]`.
#[diagnostic::on_unimplemented(
    message = "rows of `{Self}` cannot be deleted",
    label = "`{Self}` has no `delete` permission",
    note = "add `delete` to the entity's options: `#[entity(table = \"..\", delete)]`"
)]
pub trait CanDelete: Relation {}
