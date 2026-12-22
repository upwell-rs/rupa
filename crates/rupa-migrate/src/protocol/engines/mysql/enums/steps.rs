//! The step that changes the columns of an enum, in either mode.

/// The step that changes the columns of an enum. Expanded inside a mode's
/// steps module, whose helpers and imports it uses.
macro_rules! enum_steps {
    ([$($async:tt)*] [$($await:tt)*]) => {
        /// Makes `change` to each column of the enum, once all of them are
        /// checked. MySQL commits every statement by itself, so a failure
        /// after the first one leaves the attempt unresolved; running the
        /// step again goes on with the columns it finds unfinished.
        pub $($async)* fn relabel<T: Io<State = State>>(
            io: &mut T,
            change: &crate::EnumChange,
        ) -> Result<(), Error<T::Error>> {
            let mut statements = Vec::new();
            let mut keys = Vec::new();

            io.state()
                .user_state()
                .map_err(|state| Error::Database(state.into()))?;

            for column in &change.columns {
                statements.extend(checked(io, change, column) $($await)*?);
                keys.extend(
                    query(
                        io,
                        super::enums::KEYS,
                        &super::enums::keys_params(column),
                        &[SqlType::Text; 6],
                    ) $($await)*?,
                );
            }

            if statements.is_empty() {
                return Ok(());
            }

            let settings = query(io, super::enums::SETTINGS, &[], &[SqlType::Text, SqlType::I64])
                $($await)*?;
            let settings = single(settings, "session settings")?;
            let mut changed = batch(io, super::enums::RESTATING) $($await)*;

            if changed.is_ok() && super::enums::are_closed(&keys) {
                changed = batch(io, super::enums::UNCHECKED) $($await)*;
            }

            if changed.is_ok() {
                changed = restate(io, &statements) $($await)*;
            }

            let restored = execute(io, super::enums::RESTORE, &settings) $($await)*;

            if restored.is_err() {
                io.state().poisoned = true;
            }

            changed.and(restored.map(|_| ()))
        }

        /// The statements that change `column`, after comparing it with
        /// what the plans say it is.
        $($async)* fn checked<T: Io<State = State>>(
            io: &mut T,
            change: &crate::EnumChange,
            column: &crate::EnumColumn,
        ) -> Result<Vec<String>, Error<T::Error>> {
            let refused = |error: crate::EnumColumnError| Error::Validation(error.into());
            let columns = query(
                io,
                super::enums::COLUMNS,
                &super::enums::columns_params(column),
                &[SqlType::Text; 3],
            ) $($await)*?;

            if columns.is_empty() {
                return Err(refused(column.missing()));
            }

            let create = query(io, &super::enums::show_create(column), &[], &[SqlType::Text; 2])
                $($await)*?;
            let create = text(single(create, "table definition")?.swap_remove(1))
                .ok_or_else(|| refused(column.unreadable()))?;

            super::enums::statements(change, column, columns, &create).map_err(refused)
        }

        $($async)* fn restate<T: Io<State = State>>(
            io: &mut T,
            statements: &[String],
        ) -> Result<(), Error<T::Error>> {
            for statement in statements {
                io.state().dispatched = true;
                batch(io, statement) $($await)*?;
            }

            Ok(())
        }
    };
}

pub(in super::super) use enum_steps;

#[cfg(all(test, feature = "sync"))]
mod tests;
