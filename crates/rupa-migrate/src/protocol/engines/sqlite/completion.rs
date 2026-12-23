//! How SQLite's attempts end: completed or failed.

/// The SQLite steps that end an attempt. Expanded inside a mode's steps
/// module, whose helpers and imports they use: `.await` follows each IO call
/// in async mode.
macro_rules! completion_steps {
    ([$($async:tt)*] [$($await:tt)*]) => {
        /// Checks what may be committed for `attempt`: its transaction is
        /// still open, and its body left the journal as it was.
        $($async)* fn check_body<T: SqliteIo<State = State>>(
            io: &mut T,
            attempt: i64,
        ) -> Result<(), Error<T::Error>> {
            verify_owner(io) $($await)*?;
            validate_schema(io) $($await)*?;
            validate_bodies(io) $($await)*?;

            if io.state().attempt != Some(attempt) || autocommit(io) $($await)*? {
                return Err(Error::History(
                    "artifact transaction ended outside runner control".into(),
                ));
            }

            Ok(())
        }

        $($async)* fn record_completion<T: SqliteIo<State = State>>(
            io: &mut T,
            attempt: i64,
            entry: &CatalogEntry,
        ) -> Result<(), Error<T::Error>> {
            let count = execute(io, sql::FINISH, &finish(attempt, status::APPLIED, None)) $($await)*?;

            if count != 1 {
                return Err(Error::History(
                    "attempt completion did not match a running attempt".into(),
                ));
            }

            record_covered(io, entry.covers_for(super::DIALECT), attempt) $($await)*?;

            batch(io, "COMMIT") $($await)*
        }

        /// Commits the attempt's completion with the artifact's effects. The
        /// journal row already names the entry it runs; a snapshot's
        /// coverage commits with it.
        pub $($async)* fn complete<T: SqliteIo<State = State>>(
            io: &mut T,
            attempt: i64,
            entry: &CatalogEntry,
        ) -> Result<(), Error<T::Error>> {
            check_body(io, attempt) $($await)*?;

            let result = record_completion(io, attempt, entry) $($await)*;
            let state = io.state();

            if result.is_err() {
                state.poisoned = true;
            } else {
                state.attempt = None;
            }

            result
        }

        /// Rolls back the body and records its failure.
        pub $($async)* fn abort<T: SqliteIo<State = State>>(
            io: &mut T,
            attempt: i64,
        ) -> Result<(), Error<T::Error>> {
            if !autocommit(io) $($await)*?
                && let Err(error) = io.batch("ROLLBACK") $($await)*
            {
                io.state().poisoned = true;

                return Err(Error::Database(error));
            }

            verify_owner(io) $($await)*?;

            let count = execute(io, sql::FINISH, &finish(attempt, status::FAILED, None)) $($await)*?;
            let state = io.state();

            if count != 1 || state.attempt != Some(attempt) {
                state.poisoned = true;

                return Err(Error::History("cannot reconcile failed attempt".into()));
            }

            state.attempt = None;

            Ok(())
        }
    };
}

pub(super) use completion_steps;
