//! How a SQLite run claims the target under the writer lock and releases
//! the claim.

/// The SQLite steps of the durable claim. Expanded inside a mode's steps
/// module, whose helpers and imports they use: `.await` follows each IO call
/// in async mode.
macro_rules! claim_steps {
    ([$($async:tt)*] [$($await:tt)*]) => {
        /// Checks the stored stream and scheme, returning the owner claim.
        $($async)* fn check_header<T: SqliteIo<State = State>>(
            io: &mut T,
            stream: &str,
            scheme: VersionScheme,
        ) -> Result<Option<String>, Error<T::Error>> {
            let rows = query(io, sql::HEADER, &[], &[SqlType::Text; 3]) $($await)*?;
            let [stored_stream, stored_scheme, owner] =
                <[Value; 3]>::try_from(single(rows, "journal header")?)
                    .map_err(|_| Error::History("invalid journal header".into()))?;

            if text(stored_stream).as_deref() != Some(stream)
                || text(stored_scheme).as_deref() != Some(scheme.as_str())
            {
                return Err(Error::History(
                    "stream or version scheme differs from managed history".into(),
                ));
            }

            Ok(text(owner))
        }

        /// Records the running transactional attempts as rolled back. Once
        /// no runner owns the target, their transactions have ended, and
        /// completion commits with the body, so none of them committed.
        $($async)* fn reconcile<T: SqliteIo<State = State>>(io: &mut T) -> Result<Vec<i64>, Error<T::Error>> {
            let rows = query(io, sql::RECONCILABLE, &[], &[SqlType::I64]) $($await)*?;

            execute(io, sql::RECONCILE, &[]) $($await)*?;

            Ok(rows.iter().filter_map(|row| int(&row[0])).collect())
        }

        /// Creates the journal with its header row for `stream` and `scheme`.
        $($async)* fn create_journal<T: SqliteIo<State = State>>(
            io: &mut T,
            stream: &str,
            scheme: VersionScheme,
        ) -> Result<(), Error<T::Error>> {
            batch(io, sql::CREATE) $($await)*?;
            execute(
                io,
                sql::INSERT_HEADER,
                &[bound(stream), bound(scheme.as_str()), bound(CHECKSUM_FORMAT)],
            ) $($await)*?;

            Ok(())
        }

        /// Classifies `main`, creates the journal on a fresh target, checks
        /// the stream and outstanding attempts, reconciles interrupted
        /// transactional ones, and claims the target durably.
        $($async)* fn claim<T: SqliteIo<State = State>>(
            io: &mut T,
            stream: &str,
            scheme: VersionScheme,
        ) -> Result<(String, Vec<i64>), Error<T::Error>> {
            if !has_journal(io) $($await)*? {
                let objects = scalar(io, sql::USER_OBJECTS, &[], SqlType::I64) $($await)*?;

                if int(&objects) != Some(0) {
                    return Err(Error::Unmanaged);
                }

                create_journal(io, stream, scheme) $($await)*?;
            }

            if check_header(io, stream, scheme) $($await)*?.is_some() {
                return Err(Error::Busy);
            }

            let unresolved = query(io, sql::UNRESOLVED, &[], &[SqlType::I64]) $($await)*?;

            if let Some(attempt) = unresolved.first().and_then(|row| int(&row[0])) {
                return Err(Error::Uncertain(attempt));
            }

            let reconciled = reconcile(io) $($await)*?;
            let token = scalar(io, sql::TOKEN, &[], SqlType::Text) $($await)*?;
            let Some(token) = text(token) else {
                return Err(Error::History("could not create an owner token".into()));
            };

            execute(io, sql::CLAIM, &[bound(&token)]) $($await)*?;

            Ok((token, reconciled))
        }

        /// `wait` as a `busy_timeout`, in milliseconds up to `i32::MAX`.
        fn busy_millis(wait: std::time::Duration) -> i64 {
            i64::try_from(wait.as_millis().min(i32::MAX as u128)).unwrap_or(i64::from(i32::MAX))
        }

        /// Sets the connection's `busy_timeout`; a timeout that cannot be
        /// set back poisons the connection, which must then be closed.
        $($async)* fn set_busy_timeout<T: SqliteIo<State = State>>(
            io: &mut T,
            millis: i64,
        ) -> Result<(), Error<T::Error>> {
            let set = io.batch(&format!("PRAGMA busy_timeout = {millis}")) $($await)*;

            set.map_err(|error| {
                io.state().poisoned = true;

                Error::Database(error)
            })
        }

        /// Opens a `BEGIN IMMEDIATE` writer transaction on a clean session,
        /// waiting at most the lock timeout, and returns the connection's
        /// own `busy_timeout`, which is restored here if it fails.
        $($async)* fn begin_writer<T: SqliteIo<State = State>>(io: &mut T) -> Result<i64, Error<T::Error>> {
            let state = io.state();
            let busy = state.owner.is_some() || state.poisoned;
            let millis = busy_millis(state.lock_timeout);

            if busy || !autocommit(io) $($await)*? {
                return Err(Error::History(
                    "session already owns a run or is not clean".into(),
                ));
            }

            validate_connection(io) $($await)*?;

            let original = scalar(io, "PRAGMA busy_timeout", &[], SqlType::I64) $($await)*?;
            let original = int(&original).unwrap_or(0);

            batch(io, &format!("PRAGMA busy_timeout = {millis}")) $($await)*?;

            if let Err(error) = io.batch("BEGIN IMMEDIATE") $($await)* {
                set_busy_timeout(io, original) $($await)*?;

                return Err(writer_lock(error));
            }

            Ok(original)
        }

        /// [`Error::Busy`] when `BEGIN IMMEDIATE` timed out behind another
        /// connection's writer lock, as PostgreSQL and MySQL report a lock
        /// timeout; the database error otherwise.
        fn writer_lock<E: std::error::Error + SqlState + 'static>(error: E) -> Error<E> {
            if super::contended(error.sqlstate().as_deref()) {
                return Error::Busy;
            }

            Error::Database(error)
        }

        /// Claims the target under the writer lock, waiting at most the lock
        /// timeout. The connection's own `busy_timeout` is restored at
        /// release, or here when the claim fails.
        pub $($async)* fn acquire<T: SqliteIo<State = State>>(
            io: &mut T,
            stream: &str,
            scheme: VersionScheme,
        ) -> Result<Vec<i64>, Error<T::Error>> {
            let original = begin_writer(io) $($await)*?;

            match claim(io, stream, scheme) $($await)* {
                Ok((token, reconciled)) => {
                    let state = io.state();

                    state.owner = Some(token);
                    state.busy_timeout = Some(original);

                    if let Err(error) = io.batch("COMMIT") $($await)* {
                        io.state().poisoned = true;

                        return Err(Error::Database(error));
                    }

                    if let Some(wait) = io.state().lock_wait_timeout {
                        set_busy_timeout(io, busy_millis(wait)) $($await)*?;
                    }

                    Ok(reconciled)
                }
                Err(error) => {
                    if io.batch("ROLLBACK") $($await)* .is_err() {
                        io.state().poisoned = true;
                    }

                    set_busy_timeout(io, original) $($await)*?;

                    Err(error)
                }
            }
        }

        /// Releases the durable claim once no attempt or transaction is unresolved.
        pub $($async)* fn release<T: SqliteIo<State = State>>(io: &mut T) -> Result<(), Error<T::Error>> {
            verify_owner(io) $($await)*?;

            if io.state().attempt.is_some() || !autocommit(io) $($await)*? {
                io.state().poisoned = true;

                return Err(Error::History(
                    "unresolved attempt/transaction; retaining durable owner claim".into(),
                ));
            }

            let owner = io.state().owner.take().unwrap_or_default();
            let released = io.execute(sql::UNCLAIM, &[bound(&owner)]) $($await)*;

            if matches!(released, Ok(1)) {
                let original = io.state().busy_timeout.take().unwrap_or(0);

                return set_busy_timeout(io, original) $($await)*;
            }

            let state = io.state();

            state.owner = Some(owner);
            state.poisoned = true;

            match released {
                Err(error) => Err(Error::Database(error)),
                _ => Err(Error::History("owner claim changed during release".into())),
            }
        }
    };
}

pub(super) use claim_steps;
