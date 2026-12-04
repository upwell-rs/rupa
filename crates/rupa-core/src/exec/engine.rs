//! Running a query on an engine with `execute`. A buffered query
//! ([`Query::execute`]) goes through the engine's [`Completion`], which
//! decides whether the result comes back directly or as a future. A streamed
//! query ([`ExecuteRows::execute`]) goes through its [`StreamCompletion`],
//! which returns an iterator or a stream that borrows the engine.

use crate::query::{Query, QueryResult};

/// Something queries run on through [`Query::execute`].
///
/// It names its [`Completion`]: `Immediate` for a `sync::Executor`, whose
/// `execute` returns the result, or `Awaited` for an `asynchronous::Executor`,
/// whose `execute` returns a future to `.await`. Both decode the engine's raw
/// [`Outcome`](super::Outcome) into the query's result type the same way.
/// Every executor is an engine; a migration body's context is one too.
pub trait Engine {
    /// How this engine completes a query.
    type Completion;
}

/// How an engine `E` completes a query yielding `R`.
pub trait Completion<E: ?Sized, R> {
    /// What [`Query::execute`] returns.
    type Output<'e>
    where
        E: 'e,
        R: 'e;

    /// Runs `query` on `engine`.
    fn complete<'e>(engine: &'e E, query: Query<R>) -> Self::Output<'e>
    where
        R: 'e;
}

/// What [`Query::execute`] returns on engine `E` for a query yielding `R`.
pub type Executed<'e, E, R> = <<E as Engine>::Completion as Completion<E, R>>::Output<'e>;

/// How an engine `E` streams a query whose result `R` is read lazily: an
/// `Iterator` on an `Immediate` engine, a `Stream` on an `Awaited` one, of
/// rows or batches ([`Fetch`](crate::fetch::Fetch)). Only engines that hold
/// one connection, a `Portal`, stream.
pub trait StreamCompletion<E: ?Sized, R> {
    /// What [`ExecuteRows::execute`] returns: an iterator or a stream that
    /// borrows the engine for `'e`.
    type Output<'e>
    where
        E: 'e,
        R: 'e;

    /// Opens `query`'s result on `engine`.
    fn stream<'e>(engine: &'e E, query: Query<R>) -> Self::Output<'e>
    where
        R: 'e;
}

/// What [`ExecuteRows::execute`] returns on engine `E` for a streamed query
/// `R`.
pub type Streamed<'e, E, R> = <<E as Engine>::Completion as StreamCompletion<E, R>>::Output<'e>;

impl<R: QueryResult> Query<R> {
    /// Runs this query on `engine`: a sync engine returns the result, an
    /// async engine a future of it.
    ///
    /// On an async engine that future is boxed, one allocation per call,
    /// until `impl Trait` in associated types is stable; generated
    /// repository methods stay unboxed. See `Awaited`.
    ///
    /// A streamed query (`streamed`, `batches`, `batched`, or a
    /// `Query<impl Iterator>` / `Query<impl Stream>`) runs through
    /// [`ExecuteRows::execute`], under the same name.
    ///
    /// ```ignore
    /// let open = select::<Task>().filter(Task::DONE.eq(false)).all().execute(&pool)?;
    /// let open = select::<Task>().filter(Task::DONE.eq(false)).all().execute(&tx).await?;
    /// ```
    pub fn execute<'e, E>(self, engine: &'e E) -> Executed<'e, E, R>
    where
        E: Engine + ?Sized,
        E::Completion: Completion<E, R>,
        R: 'e,
    {
        <E::Completion as Completion<E, R>>::complete(engine, self)
    }
}

/// `execute` for streamed queries, in the prelude: a query whose result is
/// read lazily (`Query<impl Iterator<Item = T>>`, `Query<impl Stream<Item =
/// T>>`, or the `Query<Rows<T>>` that `streamed`, `batches` and `batched`
/// build) runs with the same `query.execute(&engine)` as any other.
///
/// It applies where [`Query::execute`] doesn't, to results that are not a
/// [`QueryResult`], so the one name covers both.
pub trait ExecuteRows<R> {
    /// Streams this query's result from `engine`, borrowing it for `'e`: a
    /// sync engine returns an `Iterator`, an async engine a `Stream` (with
    /// no `.await`: the statement is sent on its first poll). Every
    /// failure, opening the result included, is an `Err` item and the last
    /// one.
    ///
    /// While the result is open, every other statement on the same
    /// connection fails at once with
    /// [`TxError::Busy`](crate::error::TxError::Busy). On a pool the result
    /// checks a connection out on its first read and holds it until it is
    /// dropped; `Blocking` doesn't stream.
    ///
    /// `Query<impl Iterator>` streams on a sync engine only, and
    /// `Query<impl Stream>` on an async one; `Query<Rows<T>>` on both.
    ///
    /// ```ignore
    /// let tx = db.begin()?;
    /// for batch in select::<Note>().batched::<500>().execute(&tx) {
    ///     export(&batch?)?;
    /// }
    /// ```
    fn execute<'e, E>(self, engine: &'e E) -> Streamed<'e, E, R>
    where
        E: Engine + ?Sized,
        E::Completion: StreamCompletion<E, R>,
        R: 'e;
}

impl<R> ExecuteRows<R> for Query<R> {
    fn execute<'e, E>(self, engine: &'e E) -> Streamed<'e, E, R>
    where
        E: Engine + ?Sized,
        E::Completion: StreamCompletion<E, R>,
        R: 'e,
    {
        <E::Completion as StreamCompletion<E, R>>::stream(engine, self)
    }
}
