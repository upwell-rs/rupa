/// The PostgreSQL session steps for one mode, as module `$mode` over that
/// mode's `Io`: `.await` follows each IO call in async mode.
macro_rules! steps {
    ($mode:ident, [$($async:tt)*] [$($await:tt)*]) => {
        /// The PostgreSQL session steps in this mode.
        pub mod $mode {
            use rupa_core::{DialectId, SqlType, Value};

            use super::{
                Body, Connection, LOCK_NOT_AVAILABLE, Owner, State, journal, lock_parts, sql,
                standard_strings,
            };
            use crate::protocol::$mode::Io;
            use crate::protocol::{
                ATTEMPT_COLUMNS, COVERAGE_COLUMNS, HISTORY_COLUMNS, RUNNING_COLUMNS, Rows,
                UNFINISHED_COLUMNS, decode_unfinished, part_row,
                SqlState as _, absent, adoption_row, attempt_row, check_reason, check_unmanaged,
                covered_row, decode_coverage, decode_history, finish, int, records, resolve, single,
                status, text,
            };
            use crate::{
                Adoption, AdoptionError, CHECKSUM_FORMAT, CatalogEntry, Coverage, Covered, Direction,
                Error, Exclusion, HistoryEntry, Inspection, Policy, Recovery, RecoveryAction,
                RecoveryError, Unfinished, VersionScheme,
            };

            $($async)* fn query<T: Io<State = State>>(
                io: &mut T,
                sql: &str,
                params: &[Value],
                columns: &[SqlType],
            ) -> Result<Vec<Vec<Value>>, Error<T::Error>> {
                io.query(sql, params, columns) $($await)* .map_err(Error::Database)
            }

            /// The first column of the single row `sql` returns.
            $($async)* fn scalar<T: Io<State = State>>(
                io: &mut T,
                sql: &str,
                params: &[Value],
                column: SqlType,
            ) -> Result<Value, Error<T::Error>> {
                let rows = query(io, sql, params, &[column]) $($await)*?;

                Ok(single(rows, "control query")?.swap_remove(0))
            }

            $($async)* fn execute<T: Io<State = State>>(
                io: &mut T,
                sql: &str,
                params: &[Value],
            ) -> Result<u64, Error<T::Error>> {
                io.execute(sql, params) $($await)* .map_err(Error::Database)
            }

            $($async)* fn batch<T: Io<State = State>>(io: &mut T, sql: &str) -> Result<(), Error<T::Error>> {
                io.batch(sql) $($await)* .map_err(Error::Database)
            }

            $($async)* fn describe_connection<T: Io<State = State>>(
                io: &mut T,
            ) -> Result<Connection, Error<T::Error>> {
                io.clean() $($await)* .map_err(Error::Database)?;

                let rows = query(
                    io,
                    sql::DESCRIBE,
                    &[],
                    &[SqlType::Text, SqlType::Text, SqlType::Text, SqlType::Text],
                ) $($await)*?;
                let row = single(rows, "connection description")?;
                let again = scalar(io, sql::TRANSACTION_START, &[], SqlType::Text) $($await)*?;

                Connection::describe(row, text(again))
            }

            /// Verifies the runner still holds its advisory lock on this session.
            $($async)* fn verify_owner<T: Io<State = State>>(io: &mut T) -> Result<(), Error<T::Error>> {
                let lost = || {
                    Error::History("migration ownership was lost or connection is uncertain".into())
                };
                let state = io.state();
                let key = match &state.owner {
                    Some(owner) if !state.poisoned => owner.key,
                    _ => return Err(lost()),
                };
                let held = scalar(io, sql::HOLDS_LOCK, &lock_parts(key), SqlType::Bool) $($await)*?;

                if held != Value::Bool(true) {
                    io.state().poisoned = true;

                    return Err(lost());
                }

                Ok(())
            }

            $($async)* fn current_transaction<T: Io<State = State>>(
                io: &mut T,
            ) -> Result<i64, Error<T::Error>> {
                let id = scalar(io, "SELECT pg_catalog.txid_current()", &[], SqlType::I64) $($await)*?;

                int(&id).ok_or_else(|| Error::History("txid_current() returned no id".into()))
            }

            /// Sends each statement of a script as its own request: several
            /// statements in one simple query share an implicit transaction,
            /// which statements such as `CREATE INDEX CONCURRENTLY` refuse. The
            /// first failure stops the script; earlier statements stay committed.
            $($async)* fn autocommit_script<T: Io<State = State>>(
                io: &mut T,
                sql: &str,
            ) -> Result<(), Error<T::Error>> {
                let statements = crate::split_script(sql, DialectId::Postgres)
                    .map_err(|e| Error::Validation(e.into()))?;

                for (index, statement) in statements.into_iter().enumerate() {
                    // The script was split under standard strings, which
                    // [`script`] checked before the first statement. Each
                    // statement runs on its own, so one (a `DO` body, a
                    // function) can turn the setting off before the server
                    // parses the next: read it again first.
                    if index > 0 {
                        check_standard_strings(io) $($await)*?;
                    }

                    io.state().dispatch();
                    batch(io, &sql[statement]) $($await)*?;
                }

                Ok(())
            }

            /// Refuses to go on unless the session's
            /// `standard_conforming_strings` is still `on`.
            $($async)* fn check_standard_strings<T: Io<State = State>>(
                io: &mut T,
            ) -> Result<(), Error<T::Error>> {
                let setting = scalar(io, sql::STANDARD_STRINGS, &[], SqlType::Text) $($await)*?;

                standard_strings(text(setting).as_deref())
            }

            /// The owned namespace, or the connection's current one outside a run.
            $($async)* fn namespace<T: Io<State = State>>(io: &mut T) -> Result<String, Error<T::Error>> {
                let owned = io.state().owner.as_ref().map(|owner| owner.namespace.clone());

                match owned {
                    Some(namespace) => Ok(namespace),
                    None => Ok(describe_connection(io) $($await)*?.namespace),
                }
            }

            /// Reads installed history from the owned or current namespace.
            pub $($async)* fn history<T: Io<State = State>>(
                io: &mut T,
            ) -> Result<Vec<HistoryEntry>, Error<T::Error>> {
                let namespace = namespace(io) $($await)*?;

                if !has_journal(io, &namespace) $($await)*? {
                    return Ok(Vec::new());
                }

                let rows = query(io, &sql::history(&journal(&namespace)), &[], &HISTORY_COLUMNS) $($await)*?;

                decode_history(rows)
            }

            /// Journals a running attempt of `entry` in `direction`.
            pub $($async)* fn start_attempt<T: Io<State = State>>(
                io: &mut T,
                entry: &CatalogEntry,
                direction: Direction,
            ) -> Result<i64, Error<T::Error>> {
                verify_owner(io) $($await)*?;

                let state = io.state();

                if state.attempt.is_some() || state.body.is_some() {
                    return Err(Error::History(
                        "a previous attempt remains unresolved".into(),
                    ));
                }

                let journal = state.journal()?;
                let inserted = io
                    .query(
                        &sql::insert_attempt(&journal),
                        &attempt_row(entry, direction, super::DIALECT),
                        &[SqlType::I64],
                    )
                    $($await)*;
                let id = match inserted.map(|rows| rows.first().and_then(|row| int(&row[0]))) {
                    Ok(Some(id)) => id,
                    Ok(None) => {
                        io.state().poisoned = true;

                        return Err(Error::History("attempt insert returned no id".into()));
                    }
                    Err(error) => {
                        io.state().poisoned = true;

                        return Err(Error::Database(error));
                    }
                };

                io.state().attempt = Some(id);

                Ok(id)
            }

            /// An autocommit body is marked begun only after ownership is
            /// verified, so a failure here records a replayable failed attempt
            /// instead of an uncertain one: no statement has run yet.
            pub $($async)* fn begin_migration<T: Io<State = State>>(
                io: &mut T,
                policy: Policy,
            ) -> Result<(), Error<T::Error>> {
                io.forget_statements() $($await)* .map_err(Error::Database)?;

                if policy == Policy::NonTransactional {
                    verify_owner(io) $($await)*?;
                    io.state().body = Some(Body::Autocommit { dispatched: false });

                    return Ok(());
                }

                batch(io, "BEGIN") $($await)*?;

                let transaction = current_transaction(io) $($await)*?;

                io.state().body = Some(Body::Transaction(transaction));

                verify_owner(io) $($await)*
            }

            /// Runs an authorized user script in the body's transaction, or
            /// statement by statement in autocommit. Before splitting or
            /// sending anything, reads `standard_conforming_strings` again:
            /// the session checked it when it started, but a `DO` body may
            /// have changed it since. In autocommit it reads it again before
            /// each later statement too; a transactional script needs no
            /// more, since PostgreSQL parses a whole simple-query batch
            /// before it runs any of it.
            pub $($async)* fn script<T: Io<State = State>>(
                io: &mut T,
                sql: &str,
            ) -> Result<(), Error<T::Error>> {
                io.state()
                    .user_state()
                    .map_err(|state| Error::Database(state.into()))?;

                check_standard_strings(io) $($await)*?;

                let autocommit = matches!(io.state().body, Some(Body::Autocommit { .. }));
                let result = if autocommit {
                    autocommit_script(io, sql) $($await)*
                } else {
                    batch(io, sql) $($await)*
                };
                let forgotten = io.forget_statements() $($await)* .map_err(Error::Database);

                result.and(forgotten)
            }

            /// Runs schema operation `_op`, rendered as `sql`, as a script.
            pub $($async)* fn schema<T: Io<State = State>>(
                io: &mut T,
                _op: &rupa_core::schema::SchemaOp,
                sql: &str,
            ) -> Result<(), Error<T::Error>> {
                script(io, sql) $($await)*
            }

            /// Nothing to do: an enum's columns follow its type.
            pub $($async)* fn relabel<T: Io<State = State>>(
                _io: &mut T,
                _change: &crate::EnumChange,
            ) -> Result<(), Error<T::Error>> {
                Ok(())
            }

            super::locking::lock_steps!([$($async)*] [$($await)*]);
            super::bootstrap::bootstrap_steps!([$($async)*] [$($await)*]);
            super::inspect::inspect!([$($async)*] [$($await)*]);
            super::completion::completion_steps!([$($async)*] [$($await)*]);
            super::parts::part_steps!([$($async)*] [$($await)*]);
            super::recovery::recovery!([$($async)*] [$($await)*]);
            super::coverage::coverage_steps!([$($async)*] [$($await)*]);
        }
    };
}

pub(super) use steps;
