/// The MySQL steps of migrations in parts, which it has none of: it runs no
/// transactional body, and a commit in a plan does nothing without one.
macro_rules! part_steps {
    ([$($async:tt)*]) => {
        /// Nothing: every MySQL migration is one part.
        pub $($async)* fn unfinished<T: Io<State = State>>(
            _io: &mut T,
        ) -> Result<Option<Unfinished>, Error<T::Error>> {
            Ok(None)
        }

        /// Refused, since there is no transaction to commit.
        pub $($async)* fn commit_part<T: Io<State = State>>(
            _io: &mut T,
            _attempt: i64,
            _entry: &CatalogEntry,
        ) -> Result<(), Error<T::Error>> {
            Err(Error::History(
                "MySQL migration sessions have no transaction to commit a part of".into(),
            ))
        }
    };
}

pub(super) use part_steps;
