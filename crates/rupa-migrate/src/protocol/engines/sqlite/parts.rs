//! SQLite's side of migrations in parts.

/// The SQLite steps of migrations in parts: committing one, and reading how
/// far a migration got. Expanded inside a mode's steps module, whose helpers
/// and imports they use: `.await` follows each IO call in async mode.
macro_rules! part_steps {
    ([$($async:tt)*] [$($await:tt)*]) => {
        /// Reads the newest unsettled forward attempt from `main`.
        pub $($async)* fn unfinished<T: SqliteIo<State = State>>(
            io: &mut T,
        ) -> Result<Option<Unfinished>, Error<T::Error>> {
            if !has_journal(io) $($await)*? {
                return Ok(None);
            }

            let rows = query(io, sql::UNFINISHED, &[], &UNFINISHED_COLUMNS) $($await)*?;

            decode_unfinished(rows)
        }

        /// Records a committed part in the part's own transaction.
        $($async)* fn record_part<T: SqliteIo<State = State>>(
            io: &mut T,
            attempt: i64,
            entry: &CatalogEntry,
        ) -> Result<(), Error<T::Error>> {
            execute(io, sql::INSERT_PART, &part_row(entry, attempt, super::DIALECT)) $($await)*?;

            batch(io, "COMMIT") $($await)*
        }

        /// Commits a part of `entry` with the row that says so, leaving its
        /// attempt running. A failure to commit poisons the session: the
        /// next run reads from the journal whether the part committed.
        pub $($async)* fn commit_part<T: SqliteIo<State = State>>(
            io: &mut T,
            attempt: i64,
            entry: &CatalogEntry,
        ) -> Result<(), Error<T::Error>> {
            check_body(io, attempt) $($await)*?;

            let result = record_part(io, attempt, entry) $($await)*;

            if result.is_err() {
                io.state().poisoned = true;
            }

            result
        }
    };
}

pub(super) use part_steps;
