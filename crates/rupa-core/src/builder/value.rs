//! What `insert::<E>().value(..)` and `update::<E>().one(..)` take, and what
//! they give for it: a statement to go on building for a write shape, and a
//! [`Write`] for a model with nested rows.

use crate::capability::{Insertable, RowKey, Updatable};
use crate::entity::{Entity, Relation};
use crate::exec::{InsertOf, UpdateOf, Write};
use crate::model::{NestedInsert, NestedUpdate};

use super::{InsertRows, UpdateBuilder};

/// A value that `insert::<E>()` inserts: an [`Insertable<E>`] shape, or a
/// model whose nested rows are inserted with it.
///
/// Every shape is one. A model is one or the other, never both: a single
/// statement would leave out its nested rows. Code that takes shapes only
/// asks for `V: Insertable<E>`, and code that takes any value says what it
/// needs of what inserting gives, as in
/// `V: InsertValue<E, Insert = Write<E::Id, InsertOf<E, V>>>` for models
/// with nested rows.
#[diagnostic::on_unimplemented(
    message = "`{Self}` can't be inserted into `{E}`",
    note = "derive `Insertable` with `#[insertable(entity = {E})]`, or `Model` with `#[model(entity = {E}, insert)]`"
)]
pub trait InsertValue<E: Relation> {
    /// What inserting one value gives: [`InsertRows`] for a shape, and a
    /// [`Write`] of the id of its row for a model with nested rows.
    type Insert;

    /// What inserting several values gives: [`InsertRows`] for shapes, and a
    /// [`Write`] of the ids of their rows for models with nested rows.
    type InsertAll;

    /// Inserts `value`. Generated code's; not public API.
    #[doc(hidden)]
    fn insert(value: &Self) -> Self::Insert;

    /// Inserts every one of `values`. Generated code's; not public API.
    #[doc(hidden)]
    fn insert_all<'a>(values: impl IntoIterator<Item = &'a Self>) -> Self::InsertAll
    where
        Self: 'a;
}

impl<E: Relation, V: Insertable<E>> InsertValue<E> for V {
    type Insert = InsertRows<E, V>;

    type InsertAll = InsertRows<E, V>;

    fn insert(value: &Self) -> Self::Insert {
        InsertRows::new().value(value)
    }

    fn insert_all<'a>(values: impl IntoIterator<Item = &'a Self>) -> Self::InsertAll
    where
        Self: 'a,
    {
        InsertRows::new().values(values)
    }
}

/// A value that updates the row of `E` it identifies: an [`Updatable<E>`]
/// shape with a key, or a model whose nested rows are written with it.
///
/// Every shape with a key is one. A model is one or the other, never both: a
/// single statement would leave out its nested rows. Code that takes shapes
/// only asks for `V: Updatable<E>`, and code that takes any value says what
/// it needs of what updating gives, as in
/// `V: UpdateValue<E, Update = Write<(), UpdateOf<E, V>>>` for models with
/// nested rows.
#[diagnostic::on_unimplemented(
    message = "`{Self}` can't update a row of `{E}`",
    note = "derive `Updatable` with `#[updatable(entity = {E})]`, or `Model` with `#[model(entity = {E}, update)]`, and mark the key with `#[id]`"
)]
pub trait UpdateValue<E: Relation> {
    /// What updating the value's row gives: the [`UpdateBuilder`] for a
    /// shape, and a [`Write`] for a model with nested rows.
    type Update;

    /// Updates the row of `value` with `builder`. Generated code's; not
    /// public API.
    #[doc(hidden)]
    fn update(builder: UpdateBuilder<E>, value: &Self) -> Self::Update;
}

impl<E: Relation, V: Updatable<E>> UpdateValue<E> for V
where
    V::Key: RowKey,
{
    type Update = UpdateBuilder<E>;

    fn update(builder: UpdateBuilder<E>, value: &Self) -> Self::Update {
        builder.one_shape(value)
    }
}

/// Inserts `model` with its nested rows: [`InsertValue::insert`] of a model
/// that is no shape. Generated code's; not public API.
#[doc(hidden)]
pub fn insert_nested<E: Entity, M: NestedInsert<E>>(model: &M) -> Write<E::Id, InsertOf<E, M>> {
    Write::inserting(model)
}

/// Inserts every one of `models` with its nested rows:
/// [`InsertValue::insert_all`] of models that are no shapes. Generated
/// code's; not public API.
#[doc(hidden)]
pub fn insert_all_nested<'m, E: Entity, M: NestedInsert<E> + 'm>(
    models: impl IntoIterator<Item = &'m M>,
) -> Write<Vec<E::Id>, InsertOf<E, M>> {
    Write::inserting_all(models)
}

/// Updates the row of `model` with its nested rows, unless `builder` already
/// holds something: [`UpdateValue::update`] of a model that is no shape.
/// Generated code's; not public API.
#[doc(hidden)]
pub fn update_nested<E: Relation, M: NestedUpdate<E>>(
    builder: UpdateBuilder<E>,
    model: &M,
) -> Write<(), UpdateOf<E, M>> {
    builder.one_nested(model)
}
