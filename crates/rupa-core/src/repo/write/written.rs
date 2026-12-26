//! What a repository's `#[query(insert)]` and `#[query(update)]` methods do
//! with their value. The macro sees only its type's name, so the type
//! chooses, as [`InsertValue`] and [`UpdateValue`] do for the builders: a
//! shape is one statement, built once for a single row, and a model with
//! nested rows is a [`Write`], made for each call.
//!
//! [`InsertValue`]: crate::InsertValue
//! [`UpdateValue`]: crate::UpdateValue

use std::marker::PhantomData;

use super::run::{Call, Run};
use crate::arity::{Arity, Many, One};
use crate::builder::{InsertBuilder, InsertRows};
use crate::capability::{Insertable, Updatable, insert_row};
use crate::entity::{Entity, Relation};
use crate::exec::{InsertOf, UpdateOf, Write};
use crate::model::{NestedInsert, Part};
use crate::prepared::StaticQuery;
use crate::query::{AffectedResult, Query, QueryResult, RowsResult};

/// A method that returns how many rows it wrote, or whether it wrote any.
/// Not public API.
#[doc(hidden)]
#[derive(Debug)]
#[non_exhaustive]
pub enum Affected {}

/// A method with `returning`. Not public API.
#[doc(hidden)]
#[derive(Debug)]
#[non_exhaustive]
pub enum Returned {}

/// A method that returns the id of the row it inserts, or the ids of several.
/// `M` is inferred: [`Known`], unless what the method returns is no id. Not
/// public API.
#[doc(hidden)]
#[derive(Debug)]
pub struct Ids<M>(PhantomData<M>);

/// The `M` of a method that returns ids. Not public API.
#[doc(hidden)]
#[derive(Debug)]
#[non_exhaustive]
pub enum Known {}

/// The `M` of impls of [`InsertsAs`] that never apply. Beside them the
/// compiler has a choice, so that it reports a wrong id with the message of
/// that trait and not as a type mismatch inside its one impl.
#[doc(hidden)]
#[derive(Debug)]
#[non_exhaustive]
pub enum Unknown {}

/// What no insert is, but could be while its entity is still to be inferred,
/// so that the compiler does not choose before. Not public API.
#[doc(hidden)]
pub trait Never {}

impl<E: Never, V, N> Never for InsertRows<E, V, N> {}

/// What inserting values `V` gives (`Self`), as what a method of kind `K`
/// returns as an `R`. Generated code's; not public API.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "a method that inserts `{V}` can't return `{R}`",
    label = "not what this insert gives back",
    note = "`#[query(insert)]` returns `u64`, `bool`, the id of the row, or a `Vec` of the ids of several",
    note = "`#[query(insert, returning)]` returns rows of the entity, except for a model with nested rows: that is read back, as `{V}` or `Vec<{V}>`"
)]
pub trait InsertsAs<V, K, R> {
    /// What the method runs.
    type Run: Run<R>;

    /// Finishes the insert.
    fn finish(self) -> Self::Run;
}

#[diagnostic::do_not_recommend]
impl<E: Relation, V: Insertable<E>, N, R: AffectedResult> InsertsAs<V, Affected, R>
    for InsertRows<E, V, N>
{
    type Run = Query<R>;

    fn finish(self) -> Query<R> {
        self.build()
    }
}

#[diagnostic::do_not_recommend]
impl<E: Relation, V: Insertable<E>, N, R: RowsResult<Item = E>> InsertsAs<V, Returned, R>
    for InsertRows<E, V, N>
{
    type Run = Query<R>;

    fn finish(self) -> Query<R> {
        self.returning()
    }
}

#[diagnostic::do_not_recommend]
impl<E, V, N> InsertsAs<V, Ids<Known>, N::Of<E::Id>> for InsertRows<E, V, N>
where
    E: Entity,
    V: Insertable<E>,
    N: Arity<Of<E::Id>: Send>,
{
    type Run = Write<N::Of<E::Id>>;

    fn finish(self) -> Self::Run {
        self.returning_id()
    }
}

#[diagnostic::do_not_recommend]
impl<E: Entity, V, N: Arity, I, R: AffectedResult + Send> InsertsAs<V, Affected, R>
    for Write<I, InsertOf<E, V, N>>
{
    type Run = Write<R>;

    fn finish(self) -> Write<R> {
        self.counted()
    }
}

#[diagnostic::do_not_recommend]
impl<E: Entity, V: Part<Base = E> + Send, I> InsertsAs<V, Returned, V>
    for Write<I, InsertOf<E, V>>
{
    type Run = Write<V>;

    fn finish(self) -> Write<V> {
        self.reading_back::<V, One>()
    }
}

#[diagnostic::do_not_recommend]
impl<E: Entity, V: Part<Base = E> + Send, I> InsertsAs<V, Returned, Vec<V>>
    for Write<I, InsertOf<E, V, Many>>
{
    type Run = Write<Vec<V>>;

    fn finish(self) -> Write<Vec<V>> {
        self.reading_back::<V, Many>()
    }
}

#[diagnostic::do_not_recommend]
impl<E, V, N> InsertsAs<V, Ids<Known>, N::Of<E::Id>> for Write<N::Of<E::Id>, InsertOf<E, V, N>>
where
    E: Entity,
    N: Arity<Of<E::Id>: Send>,
{
    type Run = Self;

    fn finish(self) -> Self {
        self
    }
}

#[diagnostic::do_not_recommend]
impl<I: Never, V, R: Send> InsertsAs<V, Ids<Unknown>, R> for I {
    type Run = Write<R>;

    fn finish(self) -> Write<R> {
        unreachable!("no insert is `Never`")
    }
}

/// [`InsertsAs`] for one value, whose statement is built once if it is a
/// shape. Generated code's; not public API.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "a method that inserts `{V}` can't return `{R}`",
    label = "not what this insert gives back",
    note = "`#[query(insert)]` returns `u64`, `bool`, the id of the row, or a `Vec` of the ids of several",
    note = "`#[query(insert, returning)]` returns rows of the entity, except for a model with nested rows: that is read back, as `{V}` or `Vec<{V}>`"
)]
pub trait InsertsOnce<E, V, K, R: 'static>: InsertsAs<V, K, R> {
    /// Whether the statement is built once.
    const BUILT_ONCE: bool;

    /// What one call runs.
    type Call<'v>: Run<R>
    where
        V: 'v;

    /// The statement built once.
    fn build(insert: InsertBuilder<E>) -> Query<R>;

    /// A call that inserts `value`, with `query` if that is built once.
    fn call<'v>(value: &'v V, query: &'static StaticQuery<R>) -> Self::Call<'v>;
}

#[diagnostic::do_not_recommend]
impl<E, V, K, R> InsertsOnce<E, V, K, R> for InsertRows<E, V>
where
    E: Relation,
    V: Insertable<E>,
    R: QueryResult + 'static,
    Self: InsertsAs<V, K, R, Run = Query<R>>,
{
    const BUILT_ONCE: bool = true;

    type Call<'v>
        = Call<'static, 'v, R>
    where
        V: 'v;

    fn build(insert: InsertBuilder<E>) -> Query<R> {
        insert.value_slots::<V>().finish()
    }

    fn call<'v>(value: &'v V, query: &'static StaticQuery<R>) -> Call<'static, 'v, R> {
        Call {
            query,
            row: insert_row::<E, V>(value),
        }
    }
}

/// # Panics
///
/// `build` does: no call runs that statement, and [`InsertQuery::listed`]
/// leaves it out.
#[diagnostic::do_not_recommend]
impl<E, V, K, R> InsertsOnce<E, V, K, R> for Write<E::Id, InsertOf<E, V>>
where
    E: Entity,
    V: NestedInsert<E>,
    R: 'static,
    Self: InsertsAs<V, K, R>,
{
    const BUILT_ONCE: bool = false;

    type Call<'v>
        = Self::Run
    where
        V: 'v;

    fn build(_: InsertBuilder<E>) -> Query<R> {
        unreachable!("a model with nested rows has no statement built once")
    }

    fn call(value: &V, _: &'static StaticQuery<R>) -> Self::Run {
        Self::inserting([value]).finish()
    }
}

/// What updating the row of a `V`, or the rows of several, gives (`Self`), as
/// what a method that returns an `R` runs. One shape gives a statement
/// instead, whose methods return a count. Generated code's; not public API.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "a method that updates the row of `{V}` can't return `{R}`",
    label = "not what this update gives back",
    note = "for models with nested rows, `#[query(update)]` returns `()` and `#[query(update, returning)]` the model, or a `Vec` of several, read back",
    note = "for any other shape, `#[query(update)]` returns `u64` (rows updated) or `bool` (any updated)"
)]
pub trait UpdatesAs<V, R> {
    /// What the method runs.
    type Run: Run<R>;

    /// Finishes the update.
    fn finish(self) -> Self::Run;
}

#[diagnostic::do_not_recommend]
impl<E: Relation, V, N> UpdatesAs<V, ()> for Write<(), UpdateOf<E, V, N>> {
    type Run = Self;

    fn finish(self) -> Self {
        self
    }
}

#[diagnostic::do_not_recommend]
impl<E: Relation, V: Part<Base = E> + Send> UpdatesAs<V, V> for Write<(), UpdateOf<E, V>> {
    type Run = Write<V>;

    fn finish(self) -> Write<V> {
        self.reading_back::<V, One>()
    }
}

#[diagnostic::do_not_recommend]
impl<E: Relation, V: Part<Base = E> + Send> UpdatesAs<V, Vec<V>>
    for Write<(), UpdateOf<E, V, Many>>
{
    type Run = Write<Vec<V>>;

    fn finish(self) -> Write<Vec<V>> {
        self.reading_back::<V, Many>()
    }
}

#[diagnostic::do_not_recommend]
impl<E: Relation, V: Updatable<E>, R: AffectedResult + Send> UpdatesAs<V, R>
    for Write<u64, UpdateOf<E, V, Many>>
{
    type Run = Write<R>;

    fn finish(self) -> Write<R> {
        self.matched()
    }
}
