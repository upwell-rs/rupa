//! Running a query on an engine with [`Query::execute`]: the engine's
//! [`Completion`] decides whether the result comes back directly or as a
//! future.

use crate::query::Query;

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

impl<R> Query<R> {
    /// Runs this query on `engine`: a sync engine returns the result, an
    /// async engine a future of it.
    ///
    /// On an async engine that future is boxed, one allocation per call,
    /// until `impl Trait` in associated types is stable; generated
    /// repository methods stay unboxed. See `Awaited`.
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
