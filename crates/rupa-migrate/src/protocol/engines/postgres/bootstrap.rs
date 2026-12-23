//! How a PostgreSQL run starts: it validates or creates the journal under
//! the advisory lock.

/// The PostgreSQL steps that start a run. Expanded inside a mode's steps
/// module, whose helpers and imports they use: `.await` follows each IO call
/// in async mode.
macro_rules! bootstrap_steps {
    ([$($async:tt)*] [$($await:tt)*]) => {
        /// Whether the namespace holds reserved objects, which must then be a valid journal.
        $($async)* fn has_journal<T: Io<State = State>>(
            io: &mut T,
            namespace: &str,
        ) -> Result<bool, Error<T::Error>> {
            let count = scalar(
                io,
                sql::RESERVED_COUNT,
                &[Value::Text(namespace.to_owned())],
                SqlType::I64,
            ) $($await)*?;

            if int(&count) == Some(0) {
                return Ok(false);
            }

            validate_schema(io, namespace) $($await)*?;

            Ok(true)
        }

        $($async)* fn validate_schema<T: Io<State = State>>(
            io: &mut T,
            namespace: &str,
        ) -> Result<(), Error<T::Error>> {
            let actual = scalar(
                io,
                sql::SIGNATURE,
                &[Value::Text(namespace.to_owned()), Value::Text(sql::JOURNAL.to_owned())],
                SqlType::Text,
            ) $($await)*?;

            if text(actual).as_deref() != Some(sql::COLUMNS) {
                return Err(Error::History(
                    "the migration journal has an incompatible schema".into(),
                ));
            }

            let rows = query(
                io,
                &sql::integrity(&journal(namespace)),
                &[Value::Text(namespace.to_owned()), Value::Text(CHECKSUM_FORMAT.to_owned())],
                &[SqlType::I64; 4],
            ) $($await)*?;
            let row = single(rows, "journal integrity")?;
            let counts: Vec<Option<i64>> = row.iter().map(int).collect();

            if counts != [Some(0), Some(0), Some(1), Some(1)] {
                return Err(Error::History(
                    "journal ownership or singleton header is invalid".into(),
                ));
            }

            Ok(())
        }

        /// Checks the stored stream and scheme, returning the oldest
        /// unresolved nontransactional attempt.
        $($async)* fn check_header<T: Io<State = State>>(
            io: &mut T,
            journal: &str,
            stream: &str,
            scheme: VersionScheme,
        ) -> Result<Option<i64>, Error<T::Error>> {
            let rows = query(
                io,
                &sql::header(journal),
                &[],
                &[SqlType::Text, SqlType::Text, SqlType::I64],
            ) $($await)*?;
            let [stored_stream, stored_scheme, unresolved] =
                <[Value; 3]>::try_from(single(rows, "journal header")?)
                    .map_err(|_| Error::History("invalid journal header".into()))?;

            if text(stored_stream).as_deref() != Some(stream)
                || text(stored_scheme).as_deref() != Some(scheme.as_str())
            {
                return Err(Error::History(
                    "stream or version scheme differs from managed history".into(),
                ));
            }

            Ok(int(&unresolved))
        }

        /// Records the running transactional attempts as rolled back. Under
        /// the advisory lock their sessions have ended, and completion
        /// commits with the body, so none of them committed.
        $($async)* fn reconcile<T: Io<State = State>>(
            io: &mut T,
            journal: &str,
        ) -> Result<Vec<i64>, Error<T::Error>> {
            let rows = query(io, &sql::reconcile(journal), &[], &[SqlType::I64]) $($await)*?;

            Ok(rows.iter().filter_map(|row| int(&row[0])).collect())
        }

        /// Creates `journal` with its header row for `stream` and `scheme`.
        $($async)* fn create_journal<T: Io<State = State>>(
            io: &mut T,
            journal: &str,
            stream: &str,
            scheme: VersionScheme,
        ) -> Result<(), Error<T::Error>> {
            batch(io, &sql::create(journal)) $($await)*?;
            execute(
                io,
                &sql::insert_header(journal),
                &[
                    Value::Text(stream.to_owned()),
                    Value::Text(scheme.as_str().to_owned()),
                    Value::Text(CHECKSUM_FORMAT.to_owned()),
                ],
            ) $($await)*?;

            Ok(())
        }

        /// Classifies the namespace and creates the journal on a fresh target,
        /// then checks the stream and outstanding attempts and reconciles
        /// interrupted transactional ones, in one transaction under the
        /// advisory lock.
        $($async)* fn bootstrap<T: Io<State = State>>(
            io: &mut T,
            namespace: &str,
            stream: &str,
            scheme: VersionScheme,
        ) -> Result<Vec<i64>, Error<T::Error>> {
            let journal = journal(namespace);

            batch(io, "BEGIN") $($await)*?;

            if !has_journal(io, namespace) $($await)*? {
                let objects = scalar(
                    io,
                    sql::USER_OBJECTS,
                    &[Value::Text(namespace.to_owned())],
                    SqlType::I64,
                ) $($await)*?;

                if int(&objects) != Some(0) {
                    return Err(Error::Unmanaged);
                }

                create_journal(io, &journal, stream, scheme) $($await)*?;
            }

            if let Some(attempt) = check_header(io, &journal, stream, scheme) $($await)*? {
                return Err(Error::Uncertain(attempt));
            }

            let reconciled = reconcile(io, &journal) $($await)*?;

            batch(io, "COMMIT") $($await)*?;

            Ok(reconciled)
        }

        /// Takes the advisory lock and validates or creates the journal.
        pub $($async)* fn acquire<T: Io<State = State>>(
            io: &mut T,
            stream: &str,
            scheme: VersionScheme,
        ) -> Result<Vec<i64>, Error<T::Error>> {
            io.state().idle()?;

            let connection = describe_connection(io) $($await)*?;
            let key = connection.key();

            lock(io, key) $($await)*?;

            let reconciled = match bootstrap(io, &connection.namespace, stream, scheme) $($await)* {
                Ok(reconciled) => reconciled,
                Err(error) => {
                    unlock_after_failure(io, key) $($await)*;

                    return Err(error);
                }
            };

            io.state().owner = Some(Owner {
                key,
                namespace: connection.namespace,
            });

            Ok(reconciled)
        }
    };
}

pub(super) use bootstrap_steps;
