/// The SQLite session steps for one mode, as module `$mode` over that mode's
/// `SqliteIo`: `.await` follows each IO call in async mode.
macro_rules! steps {
    ($mode:ident, [$($async:tt)*] [$($await:tt)*]) => {
        /// The SQLite session steps in this mode.
        pub mod $mode {
            use rupa_core::{SqlType, Value};

            use super::{State, sql};
            use crate::protocol::$mode::SqliteIo;
            use crate::protocol::{
                COVERAGE_COLUMNS, HISTORY_COLUMNS, RUNNING_COLUMNS, Rows, SqlState,
                UNFINISHED_COLUMNS, absent, attempt_row, decode_unfinished, part_row,
                covered_row, decode_coverage, decode_history, finish, int, records, single, status,
                text,
            };
            use crate::{
                CHECKSUM_FORMAT, CatalogEntry, Coverage, Covered, Direction, Error, Exclusion,
                HistoryEntry, Inspection, Policy, StateError, Unfinished, VersionScheme,
            };

            $($async)* fn query<T: SqliteIo<State = State>>(
                io: &mut T,
                sql: &str,
                params: &[Value],
                columns: &[SqlType],
            ) -> Result<Vec<Vec<Value>>, Error<T::Error>> {
                io.query(sql, params, columns) $($await)* .map_err(Error::Database)
            }

            /// The first column of the single row `sql` returns.
            $($async)* fn scalar<T: SqliteIo<State = State>>(
                io: &mut T,
                sql: &str,
                params: &[Value],
                column: SqlType,
            ) -> Result<Value, Error<T::Error>> {
                let rows = query(io, sql, params, &[column]) $($await)*?;

                Ok(single(rows, "control query")?.swap_remove(0))
            }

            $($async)* fn execute<T: SqliteIo<State = State>>(
                io: &mut T,
                sql: &str,
                params: &[Value],
            ) -> Result<u64, Error<T::Error>> {
                io.execute(sql, params) $($await)* .map_err(Error::Database)
            }

            $($async)* fn batch<T: SqliteIo<State = State>>(io: &mut T, sql: &str) -> Result<(), Error<T::Error>> {
                io.batch(sql) $($await)* .map_err(Error::Database)
            }

            $($async)* fn autocommit<T: SqliteIo<State = State>>(io: &mut T) -> Result<bool, Error<T::Error>> {
                io.is_autocommit() $($await)* .map_err(Error::Database)
            }

            /// `value` as text.
            fn bound(value: &str) -> Value {
                Value::Text(value.to_owned())
            }

            $($async)* fn validate_connection<T: SqliteIo<State = State>>(
                io: &mut T,
            ) -> Result<(), Error<T::Error>> {
                io.clean() $($await)* .map_err(Error::Database)?;

                if !autocommit(io) $($await)*? {
                    return Err(Error::History(
                        "connection is already inside an application transaction".into(),
                    ));
                }

                let writable = scalar(io, sql::WRITABLE_SCHEMA, &[], SqlType::I64) $($await)*?;

                if int(&writable) != Some(0) {
                    return Err(Error::History(
                        "writable_schema must be disabled on migration connections".into(),
                    ));
                }

                let attached = scalar(io, sql::ATTACHED, &[], SqlType::I64) $($await)*?;
                let temporary = scalar(io, sql::TEMPORARY, &[], SqlType::I64) $($await)*?;

                if int(&attached) != Some(0) || int(&temporary) != Some(0) {
                    return Err(Error::History(
                        "migration sessions require only main and an empty temp namespace".into(),
                    ));
                }

                Ok(())
            }

            $($async)* fn verify_owner<T: SqliteIo<State = State>>(io: &mut T) -> Result<(), Error<T::Error>> {
                let Some(owner) = io.state().owner.clone() else {
                    return Err(Error::History("migration connection does not own the target".into()));
                };
                let stored = scalar(io, sql::OWNER, &[], SqlType::Text) $($await)*?;

                if text(stored).as_deref() != Some(owner.as_str()) || io.state().poisoned {
                    return Err(Error::History(
                        "migration ownership was lost or connection is uncertain".into(),
                    ));
                }

                Ok(())
            }

            $($async)* fn has_journal<T: SqliteIo<State = State>>(io: &mut T) -> Result<bool, Error<T::Error>> {
                let names = query(io, sql::RESERVED, &[], &[SqlType::Text]) $($await)*?;

                if names.is_empty() {
                    return Ok(false);
                }

                validate_schema(io) $($await)*?;

                Ok(true)
            }

            $($async)* fn validate_schema<T: SqliteIo<State = State>>(io: &mut T) -> Result<(), Error<T::Error>> {
                let actual = query(io, sql::TABLE_SQL, &[bound(sql::JOURNAL)], &[SqlType::Text]) $($await)*?;
                let actual = actual.into_iter().next().and_then(|mut row| text(row.swap_remove(0)));

                if actual.as_deref() != Some(sql::definition()) {
                    return Err(Error::History(
                        "the migration journal has an incompatible schema".into(),
                    ));
                }

                let extra = scalar(io, sql::EXTRA, &[], SqlType::I64) $($await)*?;
                let headers = query(io, sql::HEADERS, &[bound(CHECKSUM_FORMAT)], &[SqlType::I64; 2]) $($await)*?;
                let headers: Vec<Option<i64>> = single(headers, "journal headers")?.iter().map(int).collect();

                if int(&extra) != Some(0) || headers != [Some(1), Some(1)] {
                    return Err(Error::History(
                        "journal ownership/signature or singleton header is invalid".into(),
                    ));
                }

                let maximum = scalar(io, sql::MAX_ID, &[], SqlType::I64) $($await)*?;
                let sequences = query(io, sql::SEQUENCE, &[], &[SqlType::I64]) $($await)*?;
                let sequences: Vec<Option<i64>> = sequences.iter().map(|row| int(&row[0])).collect();
                let maximum = int(&maximum);

                if !(sequences.is_empty() && maximum == Some(0) || sequences == [maximum]) {
                    return Err(Error::History(
                        "the migration journal's id sequence was changed".into(),
                    ));
                }

                Ok(())
            }

            /// Refuses a trigger or view in `main` whose definition names a
            /// reserved object: it would run later without the authorizer.
            $($async)* fn validate_bodies<T: SqliteIo<State = State>>(io: &mut T) -> Result<(), Error<T::Error>> {
                let bodies = query(io, sql::BODIES, &[], &[SqlType::Text; 2]) $($await)*?;

                for row in bodies {
                    let [name, definition] = <[Value; 2]>::try_from(row)
                        .map_err(|_| Error::History("invalid trigger or view row".into()))?;
                    let definition = text(definition).unwrap_or_default();

                    if super::references_reserved(&definition) {
                        return Err(Error::ReservedReference(text(name).unwrap_or_default()));
                    }
                }

                Ok(())
            }

            /// Admits user statements: owned, unpoisoned, inside the attempt's
            /// transaction. Installs the authorizer; [`user_end`] removes it.
            pub $($async)* fn user_begin<T: SqliteIo<State = State>>(io: &mut T) -> Result<(), T::Error> {
                io.state().user_state()?;

                if io.is_autocommit() $($await)*? {
                    return Err(StateError::NoTransaction.into());
                }

                io.authorizer(true) $($await)*
            }

            /// Removes the authorizer [`user_begin`] installed.
            pub $($async)* fn user_end<T: SqliteIo<State = State>>(io: &mut T) -> Result<(), T::Error> {
                io.authorizer(false) $($await)*
            }

            /// Reads installed history from `main`.
            pub $($async)* fn history<T: SqliteIo<State = State>>(
                io: &mut T,
            ) -> Result<Vec<HistoryEntry>, Error<T::Error>> {
                if !has_journal(io) $($await)*? {
                    return Ok(Vec::new());
                }

                let rows = query(io, sql::HISTORY, &[], &HISTORY_COLUMNS) $($await)*?;

                decode_history(rows)
            }

            /// Journals a running attempt of `entry` in `direction`.
            pub $($async)* fn start_attempt<T: SqliteIo<State = State>>(
                io: &mut T,
                entry: &CatalogEntry,
                direction: Direction,
            ) -> Result<i64, Error<T::Error>> {
                verify_owner(io) $($await)*?;

                if io.state().attempt.is_some() || !autocommit(io) $($await)*? {
                    return Err(Error::History(
                        "a previous attempt remains unresolved".into(),
                    ));
                }

                let inserted = io
                    .execute(
                        sql::INSERT_ATTEMPT,
                        &attempt_row(entry, direction, super::DIALECT),
                    )
                    $($await)*;

                if let Err(error) = inserted {
                    io.state().poisoned = true;

                    return Err(Error::Database(error));
                }

                let id = scalar(io, "SELECT last_insert_rowid()", &[], SqlType::I64) $($await)*?;
                let Some(id) = int(&id) else {
                    io.state().poisoned = true;

                    return Err(Error::History("invalid attempt id".into()));
                };

                io.state().attempt = Some(id);

                Ok(id)
            }

            /// Opens the attempt's immediate transaction.
            pub $($async)* fn begin_migration<T: SqliteIo<State = State>>(
                io: &mut T,
                policy: Policy,
            ) -> Result<(), Error<T::Error>> {
                if !super::POLICIES.contains(&policy) {
                    return Err(Error::History(format!(
                        "SQLite migration sessions cannot run {policy:?} bodies"
                    )));
                }

                io.batch("BEGIN IMMEDIATE") $($await)* .map_err(writer_lock)?;

                verify_owner(io) $($await)*
            }

            /// Runs an authorized user script in the attempt's transaction.
            pub $($async)* fn script<T: SqliteIo<State = State>>(
                io: &mut T,
                sql: &str,
            ) -> Result<(), Error<T::Error>> {
                user_begin(io) $($await)* .map_err(Error::Database)?;

                let result = io.batch(sql) $($await)*;
                let ended = user_end(io) $($await)*;

                result.and(ended).map_err(Error::Database)
            }

            /// Runs schema operation `_op`, rendered as `sql`, as a script.
            pub $($async)* fn schema<T: SqliteIo<State = State>>(
                io: &mut T,
                _op: &rupa_core::schema::SchemaOp,
                sql: &str,
            ) -> Result<(), Error<T::Error>> {
                script(io, sql) $($await)*
            }

            super::claim::claim_steps!([$($async)*] [$($await)*]);
            super::inspect::inspect!([$($async)*] [$($await)*]);
            super::completion::completion_steps!([$($async)*] [$($await)*]);
            super::parts::part_steps!([$($async)*] [$($await)*]);
            super::recovery::recovery!([$($async)*] [$($await)*]);
            super::coverage::coverage_steps!([$($async)*] [$($await)*]);
            super::enums::enum_steps!([$($async)*] [$($await)*]);
        }
    };
}

pub(super) use steps;
