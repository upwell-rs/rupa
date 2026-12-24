//! PostgreSQL's side of migrations in parts.

/// The PostgreSQL steps of migrations in parts: committing one, and reading
/// how far a migration got. Expanded inside a mode's steps module, whose
/// helpers and imports they use: `.await` follows each IO call in async mode.
macro_rules! part_steps {
    ([$($async:tt)*] [$($await:tt)*]) => {
        /// Reads the newest unsettled forward attempt from the owned or
        /// current namespace.
        pub $($async)* fn unfinished<T: Io<State = State>>(
            io: &mut T,
        ) -> Result<Option<Unfinished>, Error<T::Error>> {
            let namespace = namespace(io) $($await)*?;

            if !has_journal(io, &namespace) $($await)*? {
                return Ok(None);
            }

            unfinished_in(io, &journal(&namespace)) $($await)*
        }

        $($async)* fn unfinished_in<T: Io<State = State>>(
            io: &mut T,
            journal: &str,
        ) -> Result<Option<Unfinished>, Error<T::Error>> {
            let rows = query(io, &sql::unfinished(journal), &[], &UNFINISHED_COLUMNS) $($await)*?;

            decode_unfinished(rows)
        }

        /// Commits a part's effects with the row that says so.
        $($async)* fn checked_part<T: Io<State = State>>(
            io: &mut T,
            attempt: i64,
            entry: &CatalogEntry,
        ) -> Result<(), Error<T::Error>> {
            let journal = check_body(io, attempt) $($await)*?;

            execute(io, &sql::insert_part(&journal), &part_row(entry, attempt, super::DIALECT)) $($await)*?;

            batch(io, "COMMIT") $($await)*
        }

        /// Commits a part of `entry`, leaving its attempt running without a
        /// body. A failure poisons the session: the next run reads from the
        /// journal whether the part committed.
        pub $($async)* fn commit_part<T: Io<State = State>>(
            io: &mut T,
            attempt: i64,
            entry: &CatalogEntry,
        ) -> Result<(), Error<T::Error>> {
            let result = checked_part(io, attempt, entry) $($await)*;
            let state = io.state();

            if result.is_err() {
                state.poisoned = true;
            } else {
                state.body = None;
            }

            result
        }
    };
}

pub(super) use part_steps;
