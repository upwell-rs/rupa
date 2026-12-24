//! How a PostgreSQL run takes its advisory lock, bounds its session and
//! gives both back.

/// The PostgreSQL steps of the advisory lock. Expanded inside a mode's steps
/// module, whose helpers and imports they use: `.await` follows each IO call
/// in async mode.
macro_rules! lock_steps {
    ([$($async:tt)*] [$($await:tt)*]) => {
        /// Takes the session advisory lock, waiting at most the lock timeout.
        /// Session locks survive the transaction that bounds the wait.
        $($async)* fn take_lock<T: Io<State = State>>(io: &mut T, key: i64) -> Result<(), Error<T::Error>> {
            let state = io.state();
            let millis = state.lock_millis();
            let wait = !state.lock_timeout.is_zero();

            if !wait {
                let acquired = scalar(
                    io,
                    "SELECT pg_catalog.pg_try_advisory_lock($1)",
                    &[Value::I64(key)],
                    SqlType::Bool,
                ) $($await)*?;

                return if acquired == Value::Bool(true) { Ok(()) } else { Err(Error::Busy) };
            }

            let bounded = io
                .batch(&format!("BEGIN; SET LOCAL lock_timeout = '{millis}ms'"))
                $($await)*;

            if let Err(error) = bounded {
                if io.batch("ROLLBACK") $($await)* .is_err() {
                    io.state().poisoned = true;
                }

                return Err(Error::Database(error));
            }

            let locked = io.execute("SELECT pg_catalog.pg_advisory_lock($1)", &[Value::I64(key)]) $($await)*;

            if let Err(error) = locked {
                let busy = error.sqlstate().as_deref() == Some(LOCK_NOT_AVAILABLE);

                if io.batch("ROLLBACK") $($await)* .is_err() {
                    io.state().poisoned = true;
                }

                return Err(if busy { Error::Busy } else { Error::Database(error) });
            }

            let committed = io.batch("COMMIT") $($await)*;

            committed.map_err(|error| {
                io.state().poisoned = true;

                Error::Database(error)
            })
        }

        /// Takes the advisory lock, then sets the configured
        /// [`Timeouts`](super::Timeouts) on the session, so
        /// they bound the bootstrap, journal writes and bodies of the
        /// run; releases the lock if they cannot be set.
        $($async)* fn lock<T: Io<State = State>>(io: &mut T, key: i64) -> Result<(), Error<T::Error>> {
            take_lock(io, key) $($await)*?;

            if let Err(error) = set_timeouts(io) $($await)* {
                unlock_after_failure(io, key) $($await)*;

                return Err(error);
            }

            Ok(())
        }

        /// Replaces the session's own timeouts with the configured ones,
        /// keeping the replaced values for [`restore_timeouts`].
        $($async)* fn set_timeouts<T: Io<State = State>>(io: &mut T) -> Result<(), Error<T::Error>> {
            let state = io.state();

            if state.timeouts.is_unset() {
                return Ok(());
            }

            let limits = state.bounded();
            let rows = query(io, sql::TIMEOUTS, &[], &[SqlType::Text; 2]) $($await)*?;
            let own = <[Value; 2]>::try_from(single(rows, "session timeouts")?)
                .map_err(|_| Error::History("invalid session timeouts".into()))?;

            io.state().replaced = Some(own);
            query(io, sql::SET_TIMEOUTS, &limits, &[SqlType::Text; 2]) $($await)*?;

            Ok(())
        }

        /// Restores the session's own timeouts a run replaced.
        $($async)* fn restore_timeouts<T: Io<State = State>>(io: &mut T) -> Result<(), Error<T::Error>> {
            let Some(own) = io.state().replaced.take() else {
                return Ok(());
            };
            let restored = query(io, sql::SET_TIMEOUTS, &own, &[SqlType::Text; 2]) $($await)*;

            if restored.is_err() {
                io.state().replaced = Some(own);
            }

            restored.map(|_| ())
        }

        /// Releases the lock after a failed acquisition; a lock that cannot be
        /// released poisons the connection, which must then be closed.
        $($async)* fn unlock_after_failure<T: Io<State = State>>(io: &mut T, key: i64) {
            if io.batch("ROLLBACK") $($await)* .is_err() {
                io.state().poisoned = true;
            }

            if restore_timeouts(io) $($await)* .is_err() {
                io.state().poisoned = true;
            }

            let released = scalar(
                io,
                "SELECT pg_catalog.pg_advisory_unlock($1)",
                &[Value::I64(key)],
                SqlType::Bool,
            ) $($await)*;

            if !matches!(released, Ok(Value::Bool(true))) {
                io.state().poisoned = true;
            }
        }

        /// Releases the advisory lock once no attempt or body is unresolved.
        pub $($async)* fn release<T: Io<State = State>>(io: &mut T) -> Result<(), Error<T::Error>> {
            verify_owner(io) $($await)*?;

            let state = io.state();

            if state.attempt.is_some() || state.body.is_some() {
                state.poisoned = true;

                return Err(Error::History(
                    "unresolved attempt/transaction; retaining the advisory lock".into(),
                ));
            }

            let Some(key) = state.owner.as_ref().map(|owner| owner.key) else {
                return Err(Error::History(
                    "migration connection does not own the target".into(),
                ));
            };

            if let Err(error) = restore_timeouts(io) $($await)* {
                io.state().poisoned = true;

                return Err(error);
            }

            let unlocked = scalar(
                io,
                "SELECT pg_catalog.pg_advisory_unlock($1)",
                &[Value::I64(key)],
                SqlType::Bool,
            ) $($await)*;
            let state = io.state();

            match unlocked {
                Ok(Value::Bool(true)) => {
                    state.owner = None;

                    Ok(())
                }
                Ok(_) => {
                    state.poisoned = true;

                    Err(Error::History("advisory lock changed during release".into()))
                }
                Err(error) => {
                    state.poisoned = true;

                    Err(error)
                }
            }
        }
    };
}

pub(super) use lock_steps;
