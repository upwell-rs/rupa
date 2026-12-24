//! How PostgreSQL's attempts end: completed or failed.

/// The PostgreSQL steps that end an attempt. Expanded inside a mode's steps
/// module, whose helpers and imports they use: `.await` follows each IO call
/// in async mode.
macro_rules! completion_steps {
    ([$($async:tt)*] [$($await:tt)*]) => {
        /// Checks what may be committed for `attempt`, and returns the journal to
        /// record it in. A transactional body must have left the artifact
        /// transaction it was given: the transaction id proves no statement
        /// committed or replaced it. A nontransactional body's effects are already
        /// committed, so this opens a transaction of its own.
        $($async)* fn check_body<T: Io<State = State>>(
            io: &mut T,
            attempt: i64,
        ) -> Result<String, Error<T::Error>> {
            let state = io.state();
            let body = state.body;

            if state.attempt != Some(attempt) {
                return Err(Error::History(
                    "attempt completion did not match the running attempt".into(),
                ));
            }

            match body {
                Some(Body::Transaction(id)) if id == current_transaction(io) $($await)*? => {}
                Some(Body::Autocommit { .. }) => batch(io, "BEGIN") $($await)*?,
                _ => {
                    return Err(Error::History(
                        "artifact transaction ended outside runner control".into(),
                    ));
                }
            }

            verify_owner(io) $($await)*?;

            let state = io.state();
            let namespace = state.owned_namespace()?;
            let journal = state.journal()?;

            validate_schema(io, &namespace) $($await)*?;

            Ok(journal)
        }

        /// Commits the attempt's completion with the artifact's effects.
        $($async)* fn checked_completion<T: Io<State = State>>(
            io: &mut T,
            attempt: i64,
            entry: &CatalogEntry,
        ) -> Result<(), Error<T::Error>> {
            let journal = check_body(io, attempt) $($await)*?;
            let count = execute(io, &sql::finish(&journal), &finish(attempt, status::APPLIED, None)) $($await)*?;

            if count != 1 {
                return Err(Error::History(
                    "attempt completion did not match a running attempt".into(),
                ));
            }

            record_covered(io, &journal, entry.covers_for(super::DIALECT), attempt) $($await)*?;

            batch(io, "COMMIT") $($await)*
        }

        /// Records the attempt applied, poisoning the session on failure.
        /// The journal row already names the entry it runs; a snapshot's
        /// coverage commits with it.
        pub $($async)* fn complete<T: Io<State = State>>(
            io: &mut T,
            attempt: i64,
            entry: &CatalogEntry,
        ) -> Result<(), Error<T::Error>> {
            let result = checked_completion(io, attempt, entry) $($await)*;
            let state = io.state();

            if result.is_err() {
                state.poisoned = true;
            } else {
                state.attempt = None;
                state.body = None;
            }

            result
        }

        /// Once a nontransactional body dispatched a statement its effects
        /// may persist, so its attempt stays durably unresolved rather than
        /// being recorded as failed, which would permit a replay. A body
        /// refused before dispatching anything records an ordinary failure.
        pub $($async)* fn abort<T: Io<State = State>>(
            io: &mut T,
            attempt: i64,
        ) -> Result<(), Error<T::Error>> {
            match io.state().body.take() {
                Some(Body::Autocommit { dispatched: true }) => {
                    io.state().attempt = None;

                    return Err(Error::Uncertain(attempt));
                }
                Some(Body::Autocommit { dispatched: false }) | None => {}
                Some(Body::Transaction(_)) => {
                    if let Err(error) = io.batch("ROLLBACK") $($await)* {
                        io.state().poisoned = true;

                        return Err(Error::Database(error));
                    }
                }
            }

            verify_owner(io) $($await)*?;

            let journal = io.state().journal()?;
            let count = execute(io, &sql::finish(&journal), &finish(attempt, status::FAILED, None)) $($await)*?;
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
