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
//! | `update` | [`Updatable<E>`] for `E` | writing whole rows of `E` back by id: `update::<E>().values(&row)`, `#[query(update)]` |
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
//! | `Updatable` + `#[updatable(entity = E)]` | [`Updatable<E>`] | `update::<E>().values(&patch)` (keyed by its `#[id]` fields) or `.apply(&patch)`, `#[query(update)]` |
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
//! A shape is one row. A model that writes nested rows as well is none, since
//! one statement would leave them out; the builder methods take both, as
//! [`IntoInsertable`](crate::IntoInsertable) and
//! [`IntoUpdatable`](crate::IntoUpdatable).
//!
//! A shape names its columns once, as a constant, and lends its values as
//! [`ValueRef`]s borrowed from it, and a keyed update shape writes its key
//! through a [`KeyWriter`] the same way. A statement built per call copies
//! them into the query it owns; one built once binds them as they are.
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

use std::fmt;
use std::marker::PhantomData;

use crate::column::__private::with_values;
use crate::entity::{Entity, IdValues, Relation};
use crate::key::{KeyError, KeyRefs, KeyWriter, key_refs_with};
use crate::prepared::RowRefs;
use crate::value::ValueRef;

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
    note = "an update through an `Updatable` shape (`.values(..)`, `.apply(..)`) needs no capability"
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
///
/// It names its columns once, as a constant, and lends one value per column
/// for each row: text, bytes and JSON documents borrowed from the shape, so
/// a write built once binds them without copying.
///
/// ```
/// use rupa_core::capability::Insertable;
/// use rupa_core::prepared::Bind;
/// use rupa_core::value::ValueRef;
/// # use rupa_core::ColumnMeta;
/// # use rupa_core::Relation;
/// # use rupa_core::ir::TableRef;
/// # struct Users;
/// # impl Relation for Users {
/// #     const TABLE: TableRef = TableRef::new("users");
/// #     const ID_COLUMNS: &'static [&'static str] = &["id"];
/// #     const COLUMNS: &'static [ColumnMeta] = &[];
/// # }
///
/// /// A sign-up: its email, borrowed from the request.
/// struct SignUp<'a> {
///     email: &'a str,
/// }
///
/// impl Insertable<Users> for SignUp<'_> {
///     const INSERT_COLUMNS: &'static [&'static str] = &["email"];
///
///     fn insert_values(&self) -> impl Iterator<Item = ValueRef<'_>> {
///         [self.email.bind()].into_iter()
///     }
/// }
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not an insert shape for `{E}`",
    note = "derive `Insertable` on an input struct with `#[insertable(entity = {E})]`, or add `insert` to `{E}`'s `#[entity(..)]` to insert whole rows",
    note = "for a `Model`, add `insert` to its options: `#[model(entity = {E}, insert)]`; one with `insert(parent = ..)` is inserted only as a `#[loaded(insert)]` field of its parent's model",
    note = "a `Model` that writes the rows of its `#[loaded]` fields is no insert shape: only `insert::<{E}>().values(..)` and repository methods take one"
)]
pub trait Insertable<E: Relation> {
    /// The columns the shape writes, in the order of
    /// [`insert_values`](Self::insert_values).
    const INSERT_COLUMNS: &'static [&'static str];

    /// One value per column of [`INSERT_COLUMNS`](Self::INSERT_COLUMNS), in order,
    /// borrowed from the shape where the column's encoding allows. A write
    /// of a shape that gives another number of values panics.
    fn insert_values(&self) -> impl Iterator<Item = ValueRef<'_>>;
}

/// Marker for update values that do not identify a row; they apply to the
/// rows matched by an explicit filter instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoKey;

/// Marker for update values that identify their row by an id of type `I`:
/// the shape writes the id's column values with
/// [`Updatable::write_key`].
pub struct Keyed<I>(PhantomData<fn() -> I>);

impl<I> fmt::Debug for Keyed<I> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Keyed")
            .field(&std::any::type_name::<I>())
            .finish()
    }
}

/// A key that identifies one row: [`Keyed`], but not [`NoKey`].
#[diagnostic::on_unimplemented(
    message = "this update value does not identify a row (its key is `{Self}`)",
    note = "give the patch struct an `#[id]` field, or use `.apply(&value).filter(..)` to update the rows a filter matches"
)]
pub trait RowKey {}

impl<I: IdValues> RowKey for Keyed<I> {}

/// A value that describes an update to rows of `E`: an update shape.
///
/// It names every column it can set once, as a constant, and lends one
/// entry per column for each value: `Some` to set the column, `None` (a
/// patch field left out) to keep it.
///
/// ```
/// use rupa_core::capability::{Keyed, Updatable};
/// use rupa_core::key::{IdArg, KeyError, KeyWriter};
/// use rupa_core::prepared::Bind;
/// use rupa_core::value::ValueRef;
/// # use rupa_core::ColumnMeta;
/// # use rupa_core::Relation;
/// # use rupa_core::ir::TableRef;
/// # struct Users;
/// # impl Relation for Users {
/// #     const TABLE: TableRef = TableRef::new("users");
/// #     const ID_COLUMNS: &'static [&'static str] = &["id"];
/// #     const COLUMNS: &'static [ColumnMeta] = &[];
/// # }
///
/// /// A user's new nick, if any.
/// struct Rename<'a> {
///     id: i64,
///     nick: Option<&'a str>,
/// }
///
/// impl Updatable<Users> for Rename<'_> {
///     const SET_COLUMNS: &'static [&'static str] = &["nick"];
///
///     type Key = Keyed<i64>;
///
///     fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
///         self.id.write_key(key)
///     }
///
///     fn update_values(&self) -> impl Iterator<Item = Option<ValueRef<'_>>> {
///         [self.nick.map(Bind::bind)].into_iter()
///     }
/// }
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not an update shape for `{E}`",
    note = "derive `Updatable` on a patch struct with `#[updatable(entity = {E})]`, or add `update` to `{E}`'s `#[entity(..)]` to write whole rows back by id",
    note = "for a `Model`, add `update` to its options and mark its key: `#[model(entity = {E}, update)]` and `#[id]`",
    note = "a `Model` that writes the rows of its `#[loaded]` fields is no update shape: only `update::<{E}>().values(..)` and repository methods that return `()` or, with `returning`, the model take one"
)]
pub trait Updatable<E: Relation> {
    /// Every column the shape can set, in the order of
    /// [`update_values`](Self::update_values).
    const SET_COLUMNS: &'static [&'static str];

    /// [`Keyed`] over the entity's id type (`Keyed<<E as Entity>::Id>`) when
    /// the value identifies its row (update by id), [`NoKey`] when it must
    /// be combined with a filter.
    type Key;

    /// Writes the id column values of the row this value targets, in
    /// `Relation::ID_COLUMNS` order, borrowed from it. A [`NoKey`] shape
    /// writes none, which the default does.
    ///
    /// # Errors
    ///
    /// The [`KeyError`] of a key that identifies no row of `E`'s id type.
    fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
        let _ = key;

        Ok(())
    }

    /// One entry per column of [`SET_COLUMNS`](Self::SET_COLUMNS), in order: the
    /// value to set, borrowed from the shape where the column's encoding
    /// allows, or `None` to leave the column as it is. A write of a shape
    /// that gives another number of entries panics.
    fn update_values(&self) -> impl Iterator<Item = Option<ValueRef<'_>>>;
}

/// The values a call binds to an insert of `value` built once
/// ([`InsertBuilder::value_slots`](crate::builder::InsertBuilder::value_slots)),
/// borrowed from it. Never a key error. Not public API.
///
/// # Panics
///
/// If `value` does not give one value per column, as its [`Insertable`] impl
/// must.
#[doc(hidden)]
pub fn insert_row<E: Relation, V: Insertable<E> + ?Sized>(
    value: &V,
) -> Result<RowRefs<'_>, KeyError> {
    let row: RowRefs<'_> = value.insert_values().collect();

    assert_one_per_column(
        row.len(),
        V::INSERT_COLUMNS,
        "Insertable::insert_values",
        "INSERT_COLUMNS",
    );

    Ok(row)
}

/// The values a call binds to an update of the row `value` identifies,
/// built once ([`UpdateBuilder::value_slots`](crate::builder::UpdateBuilder::value_slots)):
/// its assignments, then its key. `None` when it leaves a column
/// unchanged, which that statement can't express, so the call builds its
/// own. Not public API.
///
/// # Panics
///
/// If `value` sets every column it gives an entry for, but does not give one
/// entry per column, as its [`Updatable`] impl must. An extra value would be
/// bound as the key.
#[doc(hidden)]
pub fn update_row<E: Relation, V: Updatable<E> + ?Sized>(
    value: &V,
) -> Option<Result<RowRefs<'_>, KeyError>>
where
    V::Key: RowKey,
{
    let row: Option<RowRefs<'_>> = value.update_values().collect();

    row.map(|mut row| {
        assert_one_per_column(
            row.len(),
            V::SET_COLUMNS,
            "Updatable::update_values",
            "SET_COLUMNS",
        );

        shape_key::<E, V>(value).map(|key| {
            row.extend(key.into_values());
            row
        })
    })
}

/// Panics unless a shape's `method` gave as many `values` as `columns`, its
/// `constant`, names. Values are paired with columns by position alone.
pub(crate) fn assert_one_per_column(values: usize, columns: &[&str], method: &str, constant: &str) {
    assert_eq!(
        values,
        columns.len(),
        "expected `{method}` to give one value per column of `{constant}`"
    );
}

/// The assignments of `value`: each column it sets, with the value, borrowed
/// from it.
///
/// # Panics
///
/// While iterated, if `value` does not give one entry per column, as its
/// [`Updatable`] impl must.
pub(crate) fn set_values<E: Relation, V: Updatable<E> + ?Sized>(
    value: &V,
) -> impl Iterator<Item = (&'static str, ValueRef<'_>)> {
    with_values(V::SET_COLUMNS.iter().copied(), value.update_values())
        .filter_map(|(column, value)| Some((column, value?)))
}

/// The id column values `value` writes for its row, borrowed from it, or why
/// they identify no row of `E`: what an update by id binds. Not public API.
#[doc(hidden)]
pub fn shape_key<E: Relation, V: Updatable<E> + ?Sized>(
    value: &V,
) -> Result<KeyRefs<'_>, KeyError> {
    key_refs_with(E::ID_COLUMNS.len(), |writer| value.write_key(writer))
}
