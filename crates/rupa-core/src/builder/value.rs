//! What `insert::<E>().values(..)` and `update::<E>().values(..)` take, one
//! value or several, and what they give for it: a statement to go on building
//! for a write shape, and a [`Write`] for a model with nested rows.
//!
//! [`IntoInsertable`] and [`IntoUpdatable`] are the arguments, and say in
//! their type whether that is [`One`] value or [`Many`]. [`InsertValue`] and
//! [`UpdateValue`] are the values, and choose between a shape and a model
//! with nested rows. The compiler makes both choices.

use std::borrow::Borrow;

use crate::arity::{Many, One};
use crate::capability::{Insertable, RowKey, Updatable};
use crate::entity::{Entity, Relation};
use crate::exec::{InsertOf, UpdateOf, Write};
use crate::model::{NestedInsert, NestedUpdate};

use super::{InsertRows, UpdateBuilder};

/// What `insert::<E>().values(..)` takes: a reference to one value, or
/// several (`&[V]`, `&Vec<V>`, `&[V; N]` or any iterator of `&V`), where each
/// is an [`InsertValue<E>`].
///
/// `N` is [`One`] or [`Many`] and is inferred. Generic code that passes such
/// an argument on names it, as in
/// `fn add<N, V: IntoInsertable<User, N>>(values: V) -> V::Insert`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` can't be inserted into `{E}`",
    label = "not a value of `{E}`, nor several",
    note = "`.values(..)` takes a reference to one value, or a slice, array, `Vec` or iterator of references to several",
    note = "a value derives `Insertable` with `#[insertable(entity = {E})]`, or `Model` with `#[model(entity = {E}, insert)]`; `insert` in the options of `#[entity(..)]` inserts whole rows",
    note = "a `Model` with `insert(parent = ..)` is inserted only as a `#[loaded(insert)]` field of its parent's model"
)]
pub trait IntoInsertable<E: Relation, N> {
    /// The type of each value.
    type Value: InsertValue<E>;

    /// What inserting gives: [`InsertValue::Insert`] for one value, and
    /// [`InsertValue::InsertAll`] for several.
    type Insert;

    /// Inserts the value or values. Not public API.
    #[doc(hidden)]
    fn insert(self) -> Self::Insert;

    /// The value or values, in order. Not public API.
    #[doc(hidden)]
    fn into_values(self) -> impl IntoIterator<Item: Borrow<Self::Value>>;
}

#[diagnostic::do_not_recommend]
impl<E: Relation, V: InsertValue<E>> IntoInsertable<E, One> for &V {
    type Value = V;

    type Insert = V::Insert;

    fn insert(self) -> V::Insert {
        V::insert(self)
    }

    fn into_values(self) -> impl IntoIterator<Item: Borrow<V>> {
        [self]
    }
}

#[diagnostic::do_not_recommend]
impl<'v, E, V, I> IntoInsertable<E, Many> for I
where
    E: Relation,
    V: InsertValue<E> + 'v,
    I: IntoIterator<Item = &'v V>,
{
    type Value = V;

    type Insert = V::InsertAll;

    fn insert(self) -> V::InsertAll {
        V::insert_all(self)
    }

    fn into_values(self) -> impl IntoIterator<Item: Borrow<V>> {
        self
    }
}

/// What `update::<E>().values(..)` takes: a reference to one value, or
/// several (`&[V]`, `&Vec<V>`, `&[V; N]` or any iterator of `&V`), where each
/// is an [`UpdateValue<E>`]. `N` is as in [`IntoInsertable`].
#[diagnostic::on_unimplemented(
    message = "`{Self}` can't update rows of `{E}`",
    label = "not a value that updates a row of `{E}`, nor several",
    note = "`.values(..)` takes a reference to one value, or a slice, array, `Vec` or iterator of references to several",
    note = "a value derives `Updatable` with `#[updatable(entity = {E})]`, or `Model` with `#[model(entity = {E}, update)]`, and marks the key with `#[id]`; `update` in the options of `#[entity(..)]` writes whole rows back",
    note = "a value without an `#[id]` field updates the rows a filter matches: `.apply(&value).filter(..)`"
)]
pub trait IntoUpdatable<E: Relation, N> {
    /// The type of each value.
    type Value: UpdateValue<E>;

    /// What updating gives: [`UpdateValue::Update`] for one value, and
    /// [`UpdateValue::UpdateAll`] for several.
    type Update;

    /// Updates the row or rows. Not public API.
    #[doc(hidden)]
    fn update(self) -> Self::Update;
}

#[diagnostic::do_not_recommend]
impl<E: Relation, V: UpdateValue<E>> IntoUpdatable<E, One> for &V {
    type Value = V;

    type Update = V::Update;

    fn update(self) -> V::Update {
        V::update(self)
    }
}

#[diagnostic::do_not_recommend]
impl<'v, E, V, I> IntoUpdatable<E, Many> for I
where
    E: Relation,
    V: UpdateValue<E> + 'v,
    I: IntoIterator<Item = &'v V>,
{
    type Value = V;

    type Update = V::UpdateAll;

    fn update(self) -> V::UpdateAll {
        V::update_all(self)
    }
}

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

    type InsertAll = InsertRows<E, V, Many>;

    fn insert(value: &Self) -> Self::Insert {
        InsertRows::of([value])
    }

    fn insert_all<'a>(values: impl IntoIterator<Item = &'a Self>) -> Self::InsertAll
    where
        Self: 'a,
    {
        InsertRows::of(values)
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

    /// What updating the rows of several values gives: a [`Write`], of how
    /// many rows they matched for shapes.
    type UpdateAll;

    /// Updates the row of `value`. Generated code's; not public API.
    #[doc(hidden)]
    fn update(value: &Self) -> Self::Update;

    /// Updates the row of every one of `values`. Generated code's; not
    /// public API.
    #[doc(hidden)]
    fn update_all<'a>(values: impl IntoIterator<Item = &'a Self>) -> Self::UpdateAll
    where
        Self: 'a;
}

impl<E: Relation, V: Updatable<E>> UpdateValue<E> for V
where
    V::Key: RowKey,
{
    type Update = UpdateBuilder<E>;

    type UpdateAll = Write<u64, UpdateOf<E, V, Many>>;

    fn update(value: &Self) -> Self::Update {
        UpdateBuilder::of(value)
    }

    fn update_all<'a>(values: impl IntoIterator<Item = &'a Self>) -> Self::UpdateAll
    where
        Self: 'a,
    {
        Write::updating_shapes(values)
    }
}

/// Inserts `model` with its nested rows: [`InsertValue::insert`] of a model
/// that is no shape. Generated code's; not public API.
#[doc(hidden)]
pub fn insert_nested<E: Entity, M: NestedInsert<E>>(model: &M) -> Write<E::Id, InsertOf<E, M>> {
    Write::inserting([model])
}

/// Inserts every one of `models` with its nested rows:
/// [`InsertValue::insert_all`] of models that are no shapes. Generated
/// code's; not public API.
#[doc(hidden)]
pub fn insert_all_nested<'m, E: Entity, M: NestedInsert<E> + 'm>(
    models: impl IntoIterator<Item = &'m M>,
) -> Write<Vec<E::Id>, InsertOf<E, M, Many>> {
    Write::inserting(models)
}

/// Updates the row of `model` with its nested rows: [`UpdateValue::update`]
/// of a model that is no shape. Generated code's; not public API.
#[doc(hidden)]
pub fn update_nested<E: Relation, M: NestedUpdate<E>>(model: &M) -> Write<(), UpdateOf<E, M>> {
    Write::updating([model])
}

/// Updates the row of every one of `models` with its nested rows:
/// [`UpdateValue::update_all`] of models that are no shapes. Generated
/// code's; not public API.
#[doc(hidden)]
pub fn update_all_nested<'m, E: Relation, M: NestedUpdate<E> + 'm>(
    models: impl IntoIterator<Item = &'m M>,
) -> Write<(), UpdateOf<E, M, Many>> {
    Write::updating(models)
}
