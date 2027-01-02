//! What `#[repository]` generates for the methods [`written`](super::written)
//! is about: a [`Method`] made of the parameter, given to one of the
//! functions here, which check the value, and begun by [`begin`], which
//! checks the result.

use std::marker::PhantomData;

use super::run::Run;
use super::written::{InsertsAs, InsertsOnce, UpdatesAs};
use crate::builder::{InsertBuilder, InsertValue, UpdateBuilder, UpdateValue, insert};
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

/// Inserts a value into `E`. Not public API.
#[doc(hidden)]
#[derive(Debug)]
#[must_use]
pub struct InsertOne<'v, E, V, K>(InsertBuilder<E>, &'v V, PhantomData<fn() -> K>);

/// The [`InsertOne`] of `value`. Not public API.
#[doc(hidden)]
pub fn insert_one<E, V, K>(insert: InsertBuilder<E>, value: &V) -> InsertOne<'_, E, V, K>
where
    E: Relation,
    V: InsertValue<E>,
{
    InsertOne(insert, value, PhantomData)
}

impl<E, V, K, R> Method<R> for InsertOne<'_, E, V, K>
where
    E: Relation,
    V: InsertValue<E, Insert: InsertsAs<V, K, R>>,
{
    type Run = <V::Insert as InsertsAs<V, K, R>>::Run;

    fn begin(self) -> Self::Run {
        self.0.value(self.1).finish()
    }
}

/// Inserts every one of the values `I` into `E`. Not public API.
#[doc(hidden)]
#[derive(Debug)]
#[must_use]
pub struct InsertEvery<E, I, K>(InsertBuilder<E>, I, PhantomData<fn() -> K>);

/// The [`InsertEvery`] of `values`. Not public API.
#[doc(hidden)]
pub fn insert_every<'v, E, V, I, K>(insert: InsertBuilder<E>, values: I) -> InsertEvery<E, I, K>
where
    E: Relation,
    V: InsertValue<E> + 'v,
    I: IntoIterator<Item = &'v V>,
{
    InsertEvery(insert, values, PhantomData)
}

impl<'v, E, I, V, K, R> Method<R> for InsertEvery<E, I, K>
where
    E: Relation,
    I: IntoIterator<Item = &'v V>,
    V: InsertValue<E, InsertAll: InsertsAs<V, K, R>> + 'v,
{
    type Run = <V::InsertAll as InsertsAs<V, K, R>>::Run;

    fn begin(self) -> Self::Run {
        self.0.values(self.1).finish()
    }
}

/// Updates the row of a model with nested rows. Not public API.
#[doc(hidden)]
#[derive(Debug)]
#[must_use]
pub struct UpdateOne<'v, E, V>(UpdateBuilder<E>, &'v V);

/// The [`UpdateOne`] of `value`. Not public API.
#[doc(hidden)]
pub fn update_one<E, V>(update: UpdateBuilder<E>, value: &V) -> UpdateOne<'_, E, V>
where
    E: Relation,
    V: UpdateValue<E>,
{
    UpdateOne(update, value)
}

impl<E, V, R> Method<R> for UpdateOne<'_, E, V>
where
    E: Relation,
    V: UpdateValue<E, Update: UpdatesAs<V, R>>,
{
    type Run = <V::Update as UpdatesAs<V, R>>::Run;

    fn begin(self) -> Self::Run {
        UpdatesAs::finish(self.0.one(self.1))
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
