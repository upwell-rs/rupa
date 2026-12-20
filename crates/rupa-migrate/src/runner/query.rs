//! The query execution of a runner `Context`, emitted once per mode.

/// Emits the `Sealed` and `Execute` impls of `Query<R>` on the `Context` of
/// one mode. Expands inside the mode module, whose `Session` and `Context`
/// it uses.
macro_rules! query {
    (sync) => {
        $crate::runner::query!(@emit [] [Immediate] [context query]
            [Result<R, crate::Error<S::Error>>]
            [{

                query
                    .ensure_runnable()
                    .map_err(|e| crate::Error::Database(e.into()))?;

                let outcome = context
                    .session
                    .borrow_mut()
                    .user_statement(query.statement(), query.expect())
                    .map_err(crate::Error::Database)?;

                let mut step = query.finish(outcome).map_err(|e| crate::Error::Database(e.into()))?;

                loop {
                    match step {
                        rupa_core::exec::Step::Done(result) => return Ok(result),
                        rupa_core::exec::Step::Then(pending) => {
                            let outcome = context
                                .session
                                .borrow_mut()
                                .user_statement(pending.statement(), pending.expect())
                                .map_err(crate::Error::Database)?;

                            step = pending.resume(outcome).map_err(|e| crate::Error::Database(e.into()))?;
                        }
                    }
                }
            }]);
    };
    (async) => {
        $crate::runner::query!(@emit [+ Send] [Awaited] [context query]
            [impl ::core::future::Future<Output = Result<R, crate::Error<S::Error>>> + Send]
            [async move {

                query
                    .ensure_runnable()
                    .map_err(|e| crate::Error::Database(e.into()))?;

                let outcome = context
                    .session
                    .lock()
                    .await
                    .user_statement(query.statement(), query.expect())
                    .await
                    .map_err(crate::Error::Database)?;

                let mut step = query.finish(outcome).map_err(|e| crate::Error::Database(e.into()))?;

                loop {
                    match step {
                        rupa_core::exec::Step::Done(result) => return Ok(result),
                        rupa_core::exec::Step::Then(pending) => {
                            let outcome = context
                                .session
                                .lock()
                                .await
                                .user_statement(pending.statement(), pending.expect())
                                .await
                                .map_err(crate::Error::Database)?;

                            step = pending.resume(outcome).map_err(|e| crate::Error::Database(e.into()))?;
                        }
                    }
                }
            }]);
    };
    (@emit [$($send:tt)*] [$mode:ident] [$context:ident $query:ident] [$($output:tt)*] [$($complete:tt)*]) => {
        impl<'c, S: Session, R: rupa_core::query::QueryResult $($send)*>
            rupa_core::exec::sealed::Sealed<
                Context<'c, S>,
                rupa_core::exec::Buffered<rupa_core::exec::$mode>,
            > for rupa_core::query::Query<R>
        {
        }

        /// Typed queries run on the runner-owned transaction with
        /// `query.execute(context)`; failures are [`Error::Database`](crate::Error::Database).
        impl<'c, S: Session, R: rupa_core::query::QueryResult $($send)*>
            rupa_core::exec::Execute<
                Context<'c, S>,
                rupa_core::exec::Buffered<rupa_core::exec::$mode>,
            > for rupa_core::query::Query<R>
        {
            #[allow(refining_impl_trait)]
            fn execute(self, $context: &Context<'c, S>) -> $($output)* {
                let $query = self;

                $($complete)*
            }
        }
    };
}

pub(crate) use query;
