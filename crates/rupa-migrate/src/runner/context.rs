//! What a migration body runs through, emitted for one mode from a single body.

/// Emits one mode's `Context` methods and `Planned<T>` adapter. Expands inside
/// the mode module, whose `Session`, `Migration` and `Context` it uses.
macro_rules! context {
    ([$($async:tt)*] [$($await:tt)*] [$($bound:tt)*]) => {
        impl<'c, S: Session> Context<'c, S> {
            /// A context in which `attempt` runs `plan` of `entry`, or its
            /// body without one, on `session`, after what `route` followed.
            /// Earlier attempts committed the first `committed` parts.
            fn new(
                session: &'c mut S,
                attempt: i64,
                entry: &'c crate::CatalogEntry,
                plan: Option<&'c crate::Plan>,
                committed: usize,
                route: crate::route::Route,
            ) -> Self {
                Self {
                    session: ::core::convert::From::from(session),
                    attempt,
                    entry,
                    plan,
                    committed,
                    missing_down: false,
                    warnings: Vec::new(),
                    route,
                }
            }
        }

        impl<S: Session> Context<'_, S> {
            /// Runs a script using the driver's native parser and migration authorization.
            pub $($async)* fn script(&mut self, sql: &str) -> Result<(), crate::Error<S::Error>> {
                let dialect = rupa_core::dialect::Dialect::id(self.session.get_mut().dialect());

                $crate::runner::observed!(
                    [$($await)*] $crate::runner::script(dialect),
                    self.run_script(sql, dialect)
                )
            }

            $($async)* fn run_script(
                &mut self,
                sql: &str,
                dialect: rupa_core::dialect::DialectId,
            ) -> Result<(), crate::Error<S::Error>> {
                let session = self.session.get_mut();
                let sql = crate::runner::prepare_script(sql, dialect)?;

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
                let dialect = rupa_core::dialect::Dialect::id(self.session.get_mut().dialect());
                let sent = self.route.sent(op, dialect).map_err(crate::Error::Validation);

                if !matches!(&sent, Ok(crate::route::Sent::Script(sql)) if sql.is_empty()) {
                    $crate::runner::observed!(
                        [$($await)*] $crate::runner::schema_change(op, dialect),
                        self.run_schema(op, sent)
                    )?;
                }

                self.warnings.extend(self.route.follow(self.entry.version, op, dialect));

                Ok(())
            }

            /// Runs what the schema operation `op` sends.
            $($async)* fn run_schema(
                &mut self,
                op: &rupa_core::schema::SchemaOp,
                sent: Result<crate::route::Sent, crate::Error<S::Error>>,
            ) -> Result<(), crate::Error<S::Error>> {
                let session = self.session.get_mut();

                match sent? {
                    crate::route::Sent::Script(sql) => session.schema(op, &sql) $($await)*,
                    crate::route::Sent::Columns(change) => session.relabel(&change) $($await)*,
                }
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
            /// entry's plan for `up`, its down plan for `down`. A plan in
            /// parts goes on after those that committed, and commits each
            /// but the last, which commits with the attempt's completion.
            $($async)* fn run_plan(&mut self) -> Result<(), crate::Error<S::Error>> {
                let Some(plan) = self.plan else {
                    return Err(crate::Error::History(
                        "a planned migration ran without its catalog plan".into(),
                    ));
                };

                let in_parts = self.entry.parts() > 1;
                let resumed = self.committed;

                for (index, part) in plan.parts().enumerate() {
                    if index < resumed {
                        self.skip(part)?;

                        continue;
                    }

                    if in_parts && index > resumed {
                        self.commit_part() $($await)* ?;
                    }

                    self.run_part(part) $($await)* ?;
                    self.route.end();
                }

                Ok(())
            }

            /// Takes `part`, which an earlier attempt committed.
            fn skip(&mut self, part: &[crate::Operation]) -> Result<(), crate::Error<S::Error>> {
                let dialect = rupa_core::dialect::Dialect::id(self.session.get_mut().dialect());
                let warnings = self.route.skip(self.entry.version, part, dialect)?;

                self.warnings.extend(warnings);

                Ok(())
            }

            /// Commits what the part so far did with its row in the journal,
            /// and begins the next part's transaction.
            $($async)* fn commit_part(&mut self) -> Result<(), crate::Error<S::Error>> {
                let session = self.session.get_mut();

                session.commit_part(self.attempt, self.entry) $($await)* ?;
                self.committed += 1;

                session.begin_migration(self.entry.metadata.policy) $($await)*
            }

            $($async)* fn run_part(
                &mut self,
                part: &[crate::Operation],
            ) -> Result<(), crate::Error<S::Error>> {
                for operation in part {
                    match operation {
                        crate::Operation::Sql(sql) => self.script(sql) $($await)* ?,
                        crate::Operation::Schema(op) => self.schema(op) $($await)* ?,
                        crate::Operation::Native { engine, sql } => {
                            self.native(*engine, sql) $($await)* ?
                        }
                        crate::Operation::Commit => {}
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
    };
}

pub(crate) use context;
