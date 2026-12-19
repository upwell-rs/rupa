//! The execution engine shared by both modes, compiled only with one of them.

use std::fmt::Debug;

use rupa_core::dialect::DialectId;

mod preflight;

use crate::{Error, RunError, Version};

pub(crate) use preflight::{adopted, schedule, undo};

impl<E: std::error::Error + 'static, M: std::error::Error + 'static, R: Default + Debug>
    RunError<E, M, R>
{
    pub(crate) fn infrastructure(source: Error<E>) -> Self {
        Self::Infrastructure {
            source,
            report: Box::default(),
            cleanup: Vec::new(),
        }
    }

    pub(crate) fn migration(version: Version, source: M) -> Self {
        Self::Migration {
            version,
            source,
            report: Box::default(),
            cleanup: Vec::new(),
        }
    }

    pub(crate) fn cleanup(&mut self, error: Error<E>) {
        match self {
            Self::Infrastructure { cleanup, .. } | Self::Migration { cleanup, .. } => {
                cleanup.push(error)
            }
        }
    }

    fn with_report(mut self, committed: R) -> Self {
        match &mut self {
            Self::Infrastructure { report, .. } | Self::Migration { report, .. } => {
                **report = committed
            }
        }

        self
    }
}

/// Combines a locked run with its release, never letting a release failure
/// replace the run's own error.
pub(crate) fn finish<
    E: std::error::Error + 'static,
    M: std::error::Error + 'static,
    R: Default + Debug,
>(
    result: Result<(), RunError<E, M, R>>,
    released: Result<(), Error<E>>,
    report: R,
) -> Result<R, RunError<E, M, R>> {
    match (result, released) {
        (Ok(()), Ok(())) => Ok(report),
        (Ok(()), Err(source)) => Err(RunError::infrastructure(source).with_report(report)),
        (Err(mut error), released) => {
            if let Err(cleanup) = released {
                error.cleanup(cleanup);
            }

            Err(error.with_report(report))
        }
    }
}

/// A script prepared for the session: normalized and lexically validated.
pub(crate) fn prepare_script<E: std::error::Error>(
    sql: &str,
    dialect: DialectId,
) -> Result<String, Error<E>> {
    let normalized = crate::catalog::normalize(sql, "script")?;

    crate::validate_script(&normalized, dialect).map_err(|e| Error::Validation(e.into()))?;

    Ok(normalized)
}

/// A schema operation rendered for `dialect` and checked by its script
/// grammar as [`prepare_script`] checks a user script. Rendered SQL has no
/// BOM or carriage returns, so it is validated as rendered, not normalized.
pub(crate) fn prepare_schema<E: std::error::Error>(
    op: &rupa_core::schema::SchemaOp,
    dialect: &dyn rupa_core::dialect::Dialect,
) -> Result<String, Error<E>> {
    let sql = rupa_sql::render_schema(op, dialect).map_err(|e| Error::Validation(e.into()))?;

    crate::validate_script(&sql, dialect.id()).map_err(|e| Error::Validation(e.into()))?;

    Ok(sql)
}

/// Emits one mode's execution engine from a single body: the runner, the
/// `Context` methods and the `Planned<T>` adapter. Session calls are suffixed
/// with `.await` in async mode only, so both modes share every step. Expands
/// inside the mode module, whose `Session`, `Migration` and `Context` it uses.
macro_rules! mode {
    (sync) => {
        mode!(@emit [] [] [] [] [Immediate] [context query]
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
        mode!(@emit [async] [.await] [+ Send + Sync] [+ Send] [Awaited] [context query]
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
    (@emit [$($async:tt)*] [$($await:tt)*] [$($bound:tt)*] [$($send:tt)*]
        [$mode:ident] [$context:ident $query:ident] [$($output:tt)*] [$($complete:tt)*]) => {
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

        impl<'c, S: Session> Context<'c, S> {
            /// A context running statements on `session`.
            fn new(session: &'c mut S) -> Self {
                Self {
                    session: ::core::convert::From::from(session),
                    plan: None,
                    missing_down: false,
                }
            }
        }

        impl<S: Session> Context<'_, S> {
            /// Runs a script using the driver's native parser and migration authorization.
            pub $($async)* fn script(&mut self, sql: &str) -> Result<(), crate::Error<S::Error>> {
                let session = self.session.get_mut();
                let sql = crate::runner::prepare_script(sql, rupa_core::dialect::Dialect::id(session.dialect()))?;

                session.script(&sql) $($await)*
            }

            /// Runs a schema operation, rendered for the session's dialect and
            /// checked by its script grammar like a user script.
            pub $($async)* fn schema(
                &mut self,
                op: &rupa_core::schema::SchemaOp,
            ) -> Result<(), crate::Error<S::Error>> {
                let session = self.session.get_mut();
                let sql = crate::runner::prepare_schema(op, session.dialect())?;

                session.schema(op, &sql) $($await)*
            }

            /// Runs a native script of `engine`, refused on another engine's
            /// session as preflight refuses it.
            $($async)* fn native(
                &mut self,
                engine: crate::Engine,
                sql: &str,
            ) -> Result<(), crate::Error<S::Error>> {
                let dialect = rupa_core::dialect::Dialect::id(self.session.get_mut().dialect());

                crate::catalog::native(engine, dialect).map_err(crate::Error::Validation)?;

                self.script(sql) $($await)*
            }

            /// Runs the checksummed plan of the running direction: the
            /// entry's plan for `up`, its down plan for `down`.
            $($async)* fn run_plan(&mut self) -> Result<(), crate::Error<S::Error>> {
                let Some(plan) = self.plan else {
                    return Err(crate::Error::History(
                        "a planned migration ran without its catalog plan".into(),
                    ));
                };

                for operation in plan.operations() {
                    match operation {
                        crate::Operation::Sql(sql) => self.script(sql) $($await)* ?,
                        crate::Operation::Schema(op) => self.schema(op) $($await)* ?,
                        crate::Operation::Native { engine, sql } => {
                            self.native(*engine, sql) $($await)* ?
                        }
                    }
                }

                Ok(())
            }
        }

        /// Executes the plans the catalog checksummed when the entry was
        /// built, not fresh calls to `plan()` or `down()`, so what runs is
        /// exactly what was verified.
        impl<S: Session, T: crate::PlannedMigration $($bound)*> Migration<S> for crate::Planned<T> {
            type Error = crate::Error<S::Error>;

            $($async)* fn up(&self, context: &mut Context<'_, S>) -> Result<(), Self::Error> {
                context.run_plan() $($await)*
            }

            $($async)* fn down(&self, context: &mut Context<'_, S>) -> Result<(), Self::Error> {
                context.run_plan() $($await)*
            }
        }

        mode!(@run [$($async)*] [$($await)*] [$($bound)*]
            apply, apply_locked, crate::ApplyReport, &crate::ApplyOptions);
        mode!(@run [$($async)*] [$($await)*] [$($bound)*]
            revert, revert_locked, crate::RevertReport, crate::RevertTarget);

        /// Records `recovery` against `entries`, abandoning the session if the
        /// call ends without returning.
        pub(crate) $($async)* fn recover<S: Session>(
            session: &mut S,
            stream: &str,
            scheme: crate::VersionScheme,
            entries: &[crate::CatalogEntry],
            recovery: &crate::Recovery<'_>,
        ) -> Result<(), crate::Error<S::Error>> {
            let mut guard = RunGuard { session, armed: true };
            let result = guard.session.recover(stream, scheme, entries, recovery) $($await)*;

            guard.armed = false;

            result
        }

        /// Records `adoption` of the catalog's incrementals through its
        /// boundary, abandoning the session if the call ends without returning.
        pub(crate) $($async)* fn adopt<S: Session, M>(
            session: &mut S,
            catalog: &crate::Catalog<'_, M>,
            adoption: &crate::Adoption<'_>,
        ) -> Result<crate::AdoptReport, crate::Error<S::Error>> {
            let members =
                crate::runner::adopted(catalog, adoption, rupa_core::dialect::Dialect::id(session.dialect()))?;
            let mut guard = RunGuard { session, armed: true };
            let result = guard
                .session
                .adopt(catalog.stream, catalog.scheme, adoption, &members)
                $($await)*;

            guard.armed = false;
            result?;

            Ok(crate::AdoptReport {
                adopted: members.iter().map(|member| member.version).collect(),
            })
        }

        /// Reads the target without exclusion, abandoning the session if the
        /// call ends without returning.
        pub(crate) $($async)* fn inspect<S: Session>(
            session: &mut S,
        ) -> Result<crate::Inspection, crate::Error<S::Error>> {
            let mut guard = RunGuard { session, armed: true };
            let result = guard.session.inspect() $($await)*;

            guard.armed = false;

            result
        }

        /// Abandons the session unless disarmed: the run ended without
        /// returning, through a dropped future or an unwinding panic.
        struct RunGuard<'a, S: Session> {
            session: &'a mut S,
            armed: bool,
        }

        impl<S: Session> Drop for RunGuard<'_, S> {
            fn drop(&mut self) {
                if self.armed {
                    self.session.abandon();
                }
            }
        }

        $($async)* fn apply_locked<S: Session, M: Migration<S> $($bound)*>(
            session: &mut S,
            catalog: &crate::Catalog<'_, M>,
            options: &crate::ApplyOptions,
            report: &mut crate::ApplyReport,
        ) -> Result<(), crate::RunError<S::Error, M::Error>> {
            let dialect = rupa_core::dialect::Dialect::id(session.dialect());
            let history = session.history() $($await)* .map_err(crate::RunError::infrastructure)?;
            let coverage = session.coverage() $($await)* .map_err(crate::RunError::infrastructure)?;
            let initialized = session.initialized() $($await)* .map_err(crate::RunError::infrastructure)?;
            let schedule =
                crate::runner::schedule(catalog, &history, coverage.as_ref(), initialized, options, dialect)
                    .map_err(crate::RunError::infrastructure)?;

            if let Some(snapshot) = schedule.snapshot {
                attempt(session, catalog, snapshot, crate::Direction::Up) $($await)*?;
                report.snapshot = Some(snapshot.version);
                report.covered = snapshot.covered().collect();
            }

            for entry in schedule.entries {
                attempt(session, catalog, entry, crate::Direction::Up) $($await)*?;
                report.applied.push(entry.version);

                if schedule.late.contains(&entry.version) {
                    report.late.push(entry.version);
                }
            }

            Ok(())
        }

        /// Undoes the installations `target` selects, newest first, each in
        /// its own attempt. `report.remaining` starts as the installed stack,
        /// even when the selection is refused, and loses its newest version
        /// with each completed undo.
        $($async)* fn revert_locked<S: Session, M: Migration<S> $($bound)*>(
            session: &mut S,
            catalog: &crate::Catalog<'_, M>,
            target: crate::RevertTarget,
            report: &mut crate::RevertReport,
        ) -> Result<(), crate::RunError<S::Error, M::Error, crate::RevertReport>> {
            let dialect = rupa_core::dialect::Dialect::id(session.dialect());
            let history = session.history() $($await)* .map_err(crate::RunError::infrastructure)?;
            let coverage = session.coverage() $($await)* .map_err(crate::RunError::infrastructure)?;
            let selection = crate::runner::undo(catalog, &history, coverage.as_ref(), target, dialect);

            report.remaining = history
                .iter()
                .filter_map(|record| catalog.scheme.parse(&record.version).ok())
                .collect();

            for (undoes, entry) in selection.map_err(crate::RunError::infrastructure)?.undo {
                attempt(session, catalog, entry, crate::Direction::Down { undoes }) $($await)*?;
                report.remaining.pop();
                report.reverted.push(entry.version);
            }

            Ok(())
        }

        /// Runs one journaled attempt of `entry` in `direction`: its body
        /// under the entry's policy, committed with its completion.
        $($async)* fn attempt<
            S: Session,
            M: Migration<S> $($bound)*,
            R: Default + std::fmt::Debug + Send,
        >(
            session: &mut S,
            catalog: &crate::Catalog<'_, M>,
            entry: &crate::CatalogEntry,
            direction: crate::Direction,
        ) -> Result<(), crate::RunError<S::Error, M::Error, R>> {
            let attempt = session
                .start_attempt(entry, direction)
                $($await)*
                .map_err(crate::RunError::infrastructure)?;

            if let Err(source) = session.begin_migration(entry.metadata.policy) $($await)* {
                return Err(abort(session, attempt, crate::RunError::infrastructure(source)) $($await)*);
            }

            let migration = &catalog.migrations[entry.index];
            let mut context = Context::new(&mut *session);
            let ran = match direction {
                crate::Direction::Up => {
                    context.plan = entry.plan.as_ref();

                    migration.up(&mut context) $($await)*
                }
                crate::Direction::Down { .. } => {
                    context.plan = entry.down();

                    migration.down(&mut context) $($await)*
                }
            };
            let missing = context.missing_down;

            if let Err(source) = ran {
                return Err(
                    abort(session, attempt, crate::RunError::migration(entry.version, source)) $($await)*
                );
            }

            if missing {
                let source = crate::Error::MissingDown(entry.version);

                return Err(abort(session, attempt, crate::RunError::infrastructure(source)) $($await)*);
            }

            if let Err(source) = session.complete(attempt, entry) $($await)* {
                return Err(abort(session, attempt, crate::RunError::infrastructure(source)) $($await)*);
            }

            Ok(())
        }

        /// Rolls back an unsuccessful attempt, keeping cleanup failures beside the original error.
        $($async)* fn abort<
            S: Session,
            M: std::error::Error + Send + 'static,
            R: Default + std::fmt::Debug + Send,
        >(
            session: &mut S,
            attempt: i64,
            mut error: crate::RunError<S::Error, M, R>,
        ) -> crate::RunError<S::Error, M, R> {
            if let Err(cleanup) = session.abort(attempt) $($await)* {
                error.cleanup(cleanup);
            }

            error
        }
    };
    (@run [$($async:tt)*] [$($await:tt)*] [$($bound:tt)*]
        $name:ident, $locked:ident, $report:ty, $request:ty) => {
        /// Validates the catalog for the session, then runs the request under
        /// exclusion, which it always releases. Interrupted transactional
        /// attempts found on acquisition stop the run before anything runs.
        pub(crate) $($async)* fn $name<S: Session, M: Migration<S> $($bound)*>(
            session: &mut S,
            catalog: &crate::Catalog<'_, M>,
            request: $request,
        ) -> Result<$report, crate::RunError<S::Error, M::Error, $report>> {
            let mut report = <$report>::default();

            catalog
                .check(rupa_core::dialect::Dialect::id(session.dialect()), S::POLICIES)
                .map_err(|e| crate::RunError::infrastructure(crate::Error::Validation(e)))?;

            let mut guard = RunGuard { session, armed: true };
            let reconciled = match guard.session.acquire(catalog.stream, catalog.scheme) $($await)* {
                Ok(reconciled) => reconciled,
                Err(source) => {
                    guard.armed = false;

                    return Err(crate::RunError::infrastructure(source));
                }
            };

            let result = if reconciled.is_empty() {
                $locked(&mut *guard.session, catalog, request, &mut report) $($await)*
            } else {
                Err(crate::RunError::infrastructure(crate::Error::Reconciled(reconciled)))
            };
            let released = guard.session.release() $($await)*;

            guard.armed = false;

            crate::runner::finish(result, released, report)
        }
    };
}

pub(crate) use mode;
