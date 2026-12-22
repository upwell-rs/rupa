//! The execution engine of one mode, emitted from a single body.

/// Emits one mode's execution engine from a single body: the runner, the
/// `Context` methods and the `Planned<T>` adapter, beside the query execution
/// of `query!`. Session calls are suffixed
/// with `.await` in async mode only, so both modes share every step. Expands
/// inside the mode module, whose `Session`, `Migration` and `Context` it uses.
macro_rules! mode {
    (sync) => {
        $crate::runner::query!(sync);
        mode!(@emit [] [] []);
    };
    (async) => {
        $crate::runner::query!(async);
        mode!(@emit [async] [.await] [+ Send + Sync]);
    };
    (@emit [$($async:tt)*] [$($await:tt)*] [$($bound:tt)*]) => {
        impl<'c, S: Session> Context<'c, S> {
            /// A context running migration `version`, of `plan` if it has one, on
            /// `session`, after what `route` followed.
            fn new(
                session: &'c mut S,
                version: crate::Version,
                plan: Option<&'c crate::Plan>,
                route: crate::route::Route,
            ) -> Self {
                Self {
                    session: ::core::convert::From::from(session),
                    version,
                    plan,
                    missing_down: false,
                    warnings: Vec::new(),
                    route,
                }
            }
        }

        impl<S: Session> Context<'_, S> {
            /// Runs a script using the driver's native parser and migration authorization.
            pub $($async)* fn script(&mut self, sql: &str) -> Result<(), crate::Error<S::Error>> {
                let session = self.session.get_mut();
                let sql = crate::runner::prepare_script(sql, rupa_core::dialect::Dialect::id(session.dialect()))?;

                self.route.script(&sql);

                session.script(&sql) $($await)*
            }

            /// Runs a schema operation, rendered for the session's dialect and
            /// checked by its script grammar like a user script. Without types
            /// of one's own, a step on an enum changes the columns of it that
            /// the plans so far made, and the run's report warns if it may miss
            /// one. A composite type's runs nothing there, with a warning too.
            pub $($async)* fn schema(
                &mut self,
                op: &rupa_core::schema::SchemaOp,
            ) -> Result<(), crate::Error<S::Error>> {
                let session = self.session.get_mut();
                let dialect = rupa_core::dialect::Dialect::id(session.dialect());
                let sent = self.route.sent(op, dialect).map_err(crate::Error::Validation)?;

                match &sent {
                    crate::route::Sent::Script(sql) if sql.is_empty() => {}
                    crate::route::Sent::Script(sql) => session.schema(op, sql) $($await)* ?,
                    crate::route::Sent::Columns(change) => session.relabel(change) $($await)* ?,
                }

                self.warnings.extend(self.route.follow(self.version, op, dialect));

                Ok(())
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
            let mut route = catalog.route(&history, coverage.as_ref(), dialect);
            let schedule =
                crate::runner::schedule(catalog, &history, coverage.as_ref(), initialized, options, dialect)
                    .map_err(crate::RunError::infrastructure)?;

            if let Some(snapshot) = schedule.snapshot {
                let warnings = attempt(session, catalog, snapshot, crate::Direction::Up, &mut route) $($await)*?;

                route = catalog.route_from(snapshot, dialect);
                report.snapshot = Some(snapshot.version);
                report.covered = snapshot.covered().collect();
                report.warnings.extend(warnings);
            }

            for entry in schedule.entries {
                let warnings = attempt(session, catalog, entry, crate::Direction::Up, &mut route) $($await)*?;

                report.applied.push(entry.version);
                report.warnings.extend(warnings);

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
            let mut route = catalog.route(&history, coverage.as_ref(), dialect);
            let selection = crate::runner::undo(catalog, &history, coverage.as_ref(), target, dialect);

            report.remaining = history
                .iter()
                .filter_map(|record| catalog.scheme.parse(&record.version).ok())
                .collect();

            for (undoes, entry) in selection.map_err(crate::RunError::infrastructure)?.undo {
                let warnings =
                    attempt(session, catalog, entry, crate::Direction::Down { undoes }, &mut route) $($await)*?;

                report.remaining.pop();
                report.reverted.push(entry.version);
                report.warnings.extend(warnings);
            }

            Ok(())
        }

        /// Runs one journaled attempt of `entry` in `direction`: its body
        /// under the entry's policy, committed with its completion. Returns
        /// the warnings of the steps its body ran. A planned body takes
        /// `route` along; an imperative one only makes it uncertain, since a
        /// later run can't know what its steps were.
        $($async)* fn attempt<
            S: Session,
            M: Migration<S> $($bound)*,
            R: Default + std::fmt::Debug + Send,
        >(
            session: &mut S,
            catalog: &crate::Catalog<'_, M>,
            entry: &crate::CatalogEntry,
            direction: crate::Direction,
            route: &mut crate::route::Route,
        ) -> Result<Vec<crate::Warning>, crate::RunError<S::Error, M::Error, R>> {
            let attempt = session
                .start_attempt(entry, direction)
                $($await)*
                .map_err(crate::RunError::infrastructure)?;

            if let Err(source) = session.begin_migration(entry.metadata.policy) $($await)* {
                return Err(abort(session, attempt, crate::RunError::infrastructure(source)) $($await)*);
            }

            let migration = &catalog.migrations[entry.index];
            let plan = match direction {
                crate::Direction::Up => entry.plan.as_ref(),
                crate::Direction::Down { .. } => entry.down(),
            };
            let before = if plan.is_some() {
                std::mem::take(route)
            } else {
                route.clone()
            };
            let mut context = Context::new(&mut *session, entry.version, plan, before);
            let ran = match direction {
                crate::Direction::Up => migration.up(&mut context) $($await)*,
                crate::Direction::Down { .. } => migration.down(&mut context) $($await)*,
            };
            let Context { missing_down: missing, warnings, route: after, .. } = context;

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

            if plan.is_some() {
                *route = after;
                route.end();
            } else {
                route.uncertain();
            }

            Ok(warnings)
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
