//! Renaming a label of an enum in the rows. SQLite keeps an enum as text and
//! a set as the positions of its labels, so nothing else has to change.

use rupa_core::Value;

use crate::enums::literal;
use crate::{EnumColumn, EnumColumnError};

/// The columns of table `?` in schema `?`: name, default and whether the
/// column is generated.
pub const COLUMNS: &str =
    "SELECT name, dflt_value, hidden IN (2, 3) FROM pragma_table_xinfo(?, ?) ORDER BY cid";

/// Checks foreign keys once the migration commits, so that a referenced
/// label and the ones that reference it change one after the other.
pub const DEFER: &str = "PRAGMA defer_foreign_keys = ON";

/// The parameters of [`COLUMNS`] for the table of `column`.
pub fn columns_params(column: &EnumColumn) -> [Value; 2] {
    [
        Value::Text(column.table.clone()),
        Value::Text(column.schema.clone().unwrap_or_else(|| "main".to_owned())),
    ]
}

/// Whether the rows of `column` hold the label `from`, given the rows of
/// [`COLUMNS`]: a generated column has none of its own.
///
/// # Errors
///
/// A column that doesn't exist, or whose default is `from`.
pub fn has_rows(
    column: &EnumColumn,
    from: &str,
    rows: Vec<Vec<Value>>,
) -> Result<bool, EnumColumnError> {
    let table = column.table.clone();
    let found = rows
        .into_iter()
        .find_map(|row| match <[Value; 3]>::try_from(row) {
            Ok([Value::Text(name), default, generated])
                if name.eq_ignore_ascii_case(&column.column) =>
            {
                Some((default, generated))
            }
            _ => None,
        });
    let Some((default, generated)) = found else {
        return Err(EnumColumnError::Missing {
            table,
            column: column.column.clone(),
        });
    };

    if let Value::Text(default) = default
        && default.trim_matches(['(', ')', ' ']) == literal(from)
    {
        return Err(EnumColumnError::Default {
            table,
            column: column.column.clone(),
            label: from.to_owned(),
        });
    }

    Ok(!matches!(generated, Value::I64(1)))
}

/// The step that changes the columns of an enum. Expanded inside a mode's
/// steps module, whose helpers and imports it uses.
macro_rules! enum_steps {
    ([$($async:tt)*] [$($await:tt)*]) => {
        /// Renames a label in the rows of each column of the enum, in the
        /// attempt's transaction, once all of them are checked. The updates
        /// run like a script, since they fire the tables' triggers. A new
        /// label changes nothing.
        pub $($async)* fn relabel<T: SqliteIo<State = State>>(
            io: &mut T,
            change: &crate::EnumChange,
        ) -> Result<(), Error<T::Error>> {
            let mut statements = Vec::new();

            io.state()
                .user_state()
                .map_err(|state| Error::Database(state.into()))?;

            if autocommit(io) $($await)*? {
                return Err(Error::Database(StateError::NoTransaction.into()));
            }

            let Some((from, _)) = change.rename else {
                return Ok(());
            };

            for column in &change.columns {
                let Some(statement) = change.sqlite_rename(column) else {
                    continue;
                };
                let rows = query(
                    io,
                    super::enums::COLUMNS,
                    &super::enums::columns_params(column),
                    &[SqlType::Text, SqlType::Text, SqlType::I64],
                ) $($await)*?;

                if super::enums::has_rows(column, from, rows)
                    .map_err(|error| Error::Validation(error.into()))?
                {
                    statements.push(statement);
                }
            }

            if statements.is_empty() {
                return Ok(());
            }

            batch(io, super::enums::DEFER) $($await)*?;

            script(io, &statements.join(";\n")) $($await)*
        }
    };
}

pub(super) use enum_steps;

#[cfg(test)]
mod tests;
