//! Running a query on an engine with `execute`: [`Execute`]. A buffered
//! query goes to the executor's `run`, which returns the result on a sync
//! executor and a future of it on an async one. A streamed query goes to
//! the executor's `Portal`, which returns an iterator or a stream that
//! borrows the engine.

use std::marker::PhantomData;

use crate::query::Query;

/// The mode an executor runs in: `Immediate` for a `sync::Executor`, whose
/// statements return their result, or `Awaited` for an
/// `asynchronous::Executor`, whose statements return a future to `.await`.
///
/// Every executor is an engine. Its mode is what makes it a
/// [`Connection`](crate::connection::Connection) of that mode.
pub trait Engine {
    /// `Immediate` or `Awaited`.
    type Mode;
}

/// Selects [`Execute`]'s implementation for a buffered query (`T`,
/// `Option<T>`, `Vec<T>`, `u64`, ..) in mode `M`. It is inferred and never
/// written.
#[derive(Debug)]
pub struct Buffered<M>(PhantomData<fn() -> M>);

/// Selects [`Execute`]'s implementation for a streamed query (`Rows<T>`,
/// `impl Iterator`, `impl Stream`) in mode `M`. It is inferred and never
/// written.
#[derive(Debug)]
pub struct Streamed<M>(PhantomData<fn() -> M>);

/// `execute`, in the prelude: runs a query on an engine, buffered or
/// streamed, sync or async, with the same `query.execute(&engine)`.
///
/// - A **buffered** query runs through the executor's `run`. A sync
///   executor returns `Result<R, E::Error>`, and an async one returns a
///   future of it, unboxed: the executor's own future type.
/// - A **streamed** query (`streamed`, `batches`, `batched`, or a
///   `Query<impl Iterator>` / `Query<impl Stream>`) is read lazily through
///   the executor's `Portal`. A sync engine returns an `Iterator`, and an
///   async one an `Unpin` `Stream`. Neither needs an `.await`: an async
///   stream sends the statement on its first poll. Every failure, opening
///   the result included, is an `Err` item and the last one.
///
/// `M` selects the implementation ([`Buffered`] or [`Streamed`], each in its
/// mode). It is inferred from the query and the engine, so code never names
/// it.
///
/// ```ignore
/// let open = select::<Task>().filter(Task::DONE.eq(false)).all().execute(&pool)?;
/// let open = select::<Task>().filter(Task::DONE.eq(false)).all().execute(&tx).await?;
///
/// for batch in select::<Note>().batched::<500>().execute(&tx) {
///     export(&batch?)?;
/// }
/// ```
///
/// While a streamed result is open, every other statement on the same
/// connection fails at once with
/// [`TxError::Busy`](crate::error::TxError::Busy). On a pool the result
/// checks a connection out on its first read and holds it until it is
/// dropped; `Blocking` doesn't stream. `Query<impl Iterator>` streams on a
/// sync engine only, `Query<impl Stream>` on an async one, and
/// `Query<Rows<T>>` on both.
#[diagnostic::on_unimplemented(
    message = "`{Self}` can't run on `{E}`",
    label = "not an executor for this query",
    note = "buffered results (`T`, `Option<T>`, `Vec<T>`, `u64`, `bool`, ..) run on a `sync::Executor` or an `asynchronous::Executor`",
    note = "`Query<impl Iterator>` streams on a `sync::Portal`, `Query<impl Stream>` on an `asynchronous::Portal`, `Query<Rows<T>>` on both; `Blocking` doesn't stream"
)]
pub trait Execute<E: ?Sized, M>: sealed::Sealed<E, M> {
    /// Runs this query on `engine`: the result or a future of it for a
    /// buffered query, an iterator or a stream borrowing `engine` for a
    /// streamed one. Each implementation names its own return type.
    fn execute(self, engine: &E) -> impl Sized;
}

/// The supertrait that seals [`Execute`]: only rupa and `rupa-migrate`
/// implement it; not public API.
#[doc(hidden)]
pub mod sealed {
    /// Marks the implementations of [`Execute`](super::Execute) that exist.
    pub trait Sealed<E: ?Sized, M> {}
}

/// How an engine whose mode is `Self` streams a query whose result `R` is
/// read lazily: `Immediate` from a `sync::Portal` into an `Iterator`,
/// `Awaited` from an `asynchronous::Portal` into a `Stream`. Not public
/// API: streamed queries run with [`Execute::execute`].
#[doc(hidden)]
pub trait Streams<E: ?Sized, R> {
    /// The iterator or stream, borrowing the engine for `'e`.
    type Output<'e>
    where
        E: 'e;

    /// Opens `query`'s result on `engine`.
    fn stream(engine: &E, query: Query<R>) -> Self::Output<'_>;
}

impl<E, R> sealed::Sealed<E, Streamed<E::Mode>> for Query<R>
where
    E: Engine + ?Sized,
    E::Mode: Streams<E, R>,
{
}

/// A streamed query, in the engine's own mode. Keying it on that mode
/// leaves one streamed candidate per engine, so a handle that can't stream
/// is reported with its `Portal`'s own message.
impl<E, R> Execute<E, Streamed<E::Mode>> for Query<R>
where
    E: Engine + ?Sized,
    E::Mode: Streams<E, R>,
{
    #[allow(refining_impl_trait)]
    fn execute(self, engine: &E) -> <E::Mode as Streams<E, R>>::Output<'_> {
        <E::Mode as Streams<E, R>>::stream(engine, self)
    }
}
