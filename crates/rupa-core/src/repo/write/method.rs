//! What `#[repository]` generates for the methods [`written`](super::written)
//! is about: a [`Method`] made of the parameter, given to one of the
//! functions here, which check the value, and begun by [`begin`], which
//! checks the result.

use std::marker::PhantomData;

use super::run::Run;
use super::written::{InsertsAs, InsertsOnce, UpdatesAs};
use crate::builder::{
    Fresh, InsertBuilder, InsertValue, IntoInsertable, IntoUpdatable, UpdateBuilder, insert,
};
use crate::capability::CanInsert;
use crate::entity::Relation;
use crate::prepared::{StaticQuery, StaticStatement};
use crate::query::Query;

/// One call of a method that writes and returns an `R`. Generated code's;
/// not public API.
#[doc(hidden)]
pub trait Method<R> {
    /// What the call runs.
    type Run: Run<R>;

    /// Makes what the call runs of its value.
    fn begin(self) -> Self::Run;
}

/// The statement of a method that inserts one value, built once if the value
/// is a shape. Generated code's; not public API.
#[doc(hidden)]
#[derive(Debug)]
pub struct InsertQuery<R> {
    query: StaticQuery<R>,
    built_once: bool,
}

impl<R> InsertQuery<R> {
    /// The statement, unless it is never run because the value is a model
    /// with nested rows: what `rupa::verify!` renders.
    pub fn listed(&'static self) -> Option<&'static dyn StaticStatement>
    where
        StaticQuery<R>: StaticStatement,
    {
        self.built_once.then_some(&self.query)
    }
}

/// The statement of a method of kind `K` that inserts one `V` into `E`. Not
/// public API.
#[doc(hidden)]
pub const fn insert_query<E, V, K, R: 'static>() -> InsertQuery<R>
where
    E: Relation + CanInsert,
    V: InsertValue<E, Insert: InsertsOnce<E, V, K, R>>,
{
    fn build<E, V, K, R: 'static>() -> Query<R>
    where
        E: Relation + CanInsert,
        V: InsertValue<E, Insert: InsertsOnce<E, V, K, R>>,
    {
        V::Insert::build(insert::<E>())
    }

    InsertQuery {
        query: StaticQuery::new(build::<E, V, K, R>),
        built_once: <V::Insert as InsertsOnce<E, V, K, R>>::BUILT_ONCE,
    }
}

/// Inserts a value into `E` with a statement built once, if it is a shape.
/// Not public API.
#[doc(hidden)]
#[derive(Debug)]
#[must_use]
pub struct InsertOnce<'v, E, V, K, R: 'static> {
    value: &'v V,
    query: &'static InsertQuery<R>,
    _p: PhantomData<fn() -> (E, K)>,
}

/// The [`InsertOnce`] of `value`. Not public API.
#[doc(hidden)]
pub fn insert_once<'v, E, V, K, R>(
    value: &'v V,
    query: &'static InsertQuery<R>,
) -> InsertOnce<'v, E, V, K, R>
where
    E: Relation,
    V: InsertValue<E>,
{
    InsertOnce {
        value,
        query,
        _p: PhantomData,
    }
}

impl<'v, E, V, K, R> Method<R> for InsertOnce<'v, E, V, K, R>
where
    E: Relation,
    V: InsertValue<E, Insert: InsertsOnce<E, V, K, R>>,
{
    type Run = <V::Insert as InsertsOnce<E, V, K, R>>::Call<'v>;

    fn begin(self) -> Self::Run {
        V::Insert::call(self.value, &self.query.query)
    }
}

/// Inserts the value or values `I` into `E`. Not public API.
#[doc(hidden)]
#[derive(Debug)]
#[must_use]
pub struct InsertValues<E, I, N, K>(InsertBuilder<E>, I, PhantomData<fn() -> (N, K)>);

/// The [`InsertValues`] of `values`. Not public API.
#[doc(hidden)]
pub fn insert_values<E, I, N, K>(insert: InsertBuilder<E>, values: I) -> InsertValues<E, I, N, K>
where
    E: Relation,
    I: IntoInsertable<E, N>,
{
    InsertValues(insert, values, PhantomData)
}

impl<E, I, N, K, R> Method<R> for InsertValues<E, I, N, K>
where
    E: Relation,
    I: IntoInsertable<E, N, Insert: InsertsAs<I::Value, K, R>>,
{
    type Run = <I::Insert as InsertsAs<I::Value, K, R>>::Run;

    fn begin(self) -> Self::Run {
        self.0.values(self.1).finish()
    }
}

/// Updates the row or rows of the value or values `I`, unless that is one
/// shape. Not public API.
#[doc(hidden)]
#[derive(Debug)]
#[must_use]
pub struct UpdateValues<E, I, N>(UpdateBuilder<E, Fresh>, I, PhantomData<fn() -> N>);

/// The [`UpdateValues`] of `values`. Not public API.
#[doc(hidden)]
pub fn update_values<E, I, N>(update: UpdateBuilder<E, Fresh>, values: I) -> UpdateValues<E, I, N>
where
    E: Relation,
    I: IntoUpdatable<E, N>,
{
    UpdateValues(update, values, PhantomData)
}

impl<E, I, N, R> Method<R> for UpdateValues<E, I, N>
where
    E: Relation,
    I: IntoUpdatable<E, N, Update: UpdatesAs<I::Value, R>>,
{
    type Run = <I::Update as UpdatesAs<I::Value, R>>::Run;

    fn begin(self) -> Self::Run {
        self.0.values(self.1).finish()
    }
}

/// Makes what a call of `method` runs, if that gives an `R`. Not public API.
#[doc(hidden)]
pub fn begin<R, M: Method<R>>(method: M) -> M::Run {
    method.begin()
}

/// The statements that are run of a repository's `static`s, by method name:
/// what `__rupa_statics()` returns. Not public API.
#[doc(hidden)]
pub fn listed(
    statics: impl IntoIterator<Item = (&'static str, Option<&'static dyn StaticStatement>)>,
) -> Vec<(&'static str, &'static dyn StaticStatement)> {
    statics
        .into_iter()
        .filter_map(|(method, statement)| Some((method, statement?)))
        .collect()
}
