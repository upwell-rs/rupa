//! Changing the labels of an enum's columns. MySQL's `ENUM` and `SET` list
//! them in the column, and only `MODIFY COLUMN` with the whole definition
//! changes them, so each column is restated from the definition the server
//! reports, with nothing but its labels, and a default that is a renamed
//! label, replaced.

use rupa_core::Value;

use super::rename::quoted;
use crate::enums::quote;
use crate::labels::{self, Labelled};
use crate::{EnumChange, EnumColumn, EnumColumnError};

/// The most labels a `SET` holds.
const SET_LABELS: usize = 64;

/// The columns of table `?` in schema `?` (`NULL`: the selected database):
/// name, type, and what else the server does with it.
pub const COLUMNS: &str = "
    SELECT COLUMN_NAME, COLUMN_TYPE, EXTRA
    FROM information_schema.COLUMNS
    WHERE TABLE_SCHEMA = COALESCE(?, DATABASE()) AND TABLE_NAME = ?
    ORDER BY ORDINAL_POSITION";

/// The foreign keys on a column of a table in a schema (`NULL`: the selected
/// database), given twice: each names the column, then the one it is keyed
/// with.
pub const KEYS: &str = "
    SELECT TABLE_SCHEMA, TABLE_NAME, COLUMN_NAME,
        REFERENCED_TABLE_SCHEMA, REFERENCED_TABLE_NAME, REFERENCED_COLUMN_NAME
    FROM information_schema.KEY_COLUMN_USAGE
    WHERE TABLE_SCHEMA = COALESCE(?, DATABASE()) AND TABLE_NAME = ? AND COLUMN_NAME = ?
        AND REFERENCED_COLUMN_NAME IS NOT NULL
    UNION ALL
    SELECT REFERENCED_TABLE_SCHEMA, REFERENCED_TABLE_NAME, REFERENCED_COLUMN_NAME,
        TABLE_SCHEMA, TABLE_NAME, COLUMN_NAME
    FROM information_schema.KEY_COLUMN_USAGE
    WHERE REFERENCED_TABLE_SCHEMA = COALESCE(?, DATABASE())
        AND REFERENCED_TABLE_NAME = ? AND REFERENCED_COLUMN_NAME = ?";

/// The session settings that a change replaces.
pub const SETTINGS: &str = "SELECT @@SESSION.sql_mode, @@SESSION.foreign_key_checks";

/// The settings under which a column is restated. `SHOW CREATE TABLE` escapes
/// backslashes, so its text is only read back without
/// `NO_BACKSLASH_ESCAPES`; and strict mode refuses to drop a label a row
/// still has.
pub const RESTATING: &str = "SET SESSION sql_mode = 'STRICT_ALL_TABLES'";

/// Stops checking foreign keys: MySQL refuses to move the labels of a column
/// of one while it does.
pub const UNCHECKED: &str = "SET SESSION foreign_key_checks = 0";

/// Puts back what [`SETTINGS`] read.
pub const RESTORE: &str = "SET SESSION sql_mode = ?, SESSION foreign_key_checks = ?";

/// The parameters of [`COLUMNS`] for the table of `column`.
pub fn columns_params(column: &EnumColumn) -> [Value; 2] {
    let schema = column
        .schema
        .clone()
        .map_or(Value::Null(rupa_core::SqlType::Text), Value::Text);

    [schema, Value::Text(column.table.clone())]
}

/// The parameters of [`KEYS`] for `column`.
pub fn keys_params(column: &EnumColumn) -> Vec<Value> {
    let own = columns_params(column)
        .into_iter()
        .chain([Value::Text(column.column.clone())]);

    own.clone().chain(own).collect()
}

/// Whether the rows of [`KEYS`] for every column that changes name no other
/// column, so that the keys hold again once all of them changed. Otherwise
/// MySQL has to check them, and refuses what would break one.
pub fn are_closed(keys: &[Vec<Value>]) -> bool {
    let same = |a: &[Value], b: &[Value]| {
        a.iter().zip(b).all(|names| match names {
            (Value::Text(a), Value::Text(b)) => a.eq_ignore_ascii_case(b),
            _ => false,
        })
    };

    keys.iter()
        .filter_map(|key| key.split_at_checked(3))
        .all(|(_, other)| keys.iter().any(|key| same(&key[..3], other)))
}

/// The query of the definition of the table of `column`.
pub fn show_create(column: &EnumColumn) -> String {
    format!("SHOW CREATE TABLE {}", column.table_name('`'))
}

/// A column of a table as `information_schema` reports it.
#[derive(Debug)]
struct Reported {
    name: String,
    ty: String,
    extra: String,
}

impl Reported {
    fn read(row: Vec<Value>) -> Option<Self> {
        match <[Value; 3]>::try_from(row) {
            Ok([Value::Text(name), Value::Text(ty), Value::Text(extra)]) => {
                Some(Self { name, ty, extra })
            }
            _ => None,
        }
    }

    /// Whether the server computes the column, so that no row is updated.
    fn is_generated(&self) -> bool {
        self.extra.contains("VIRTUAL GENERATED") || self.extra.contains("STORED GENERATED")
    }

    /// Whether an update of the row sets the column by itself.
    fn follows_updates(&self) -> bool {
        self.extra
            .to_ascii_lowercase()
            .contains("on update current_timestamp")
    }
}

/// The statements that make `change` to `column`, given the rows of
/// [`COLUMNS`] and the text `SHOW CREATE TABLE` returns; none if it is made
/// already. A column that an interrupted run left with both the old and the
/// new label goes on from there.
pub fn statements(
    change: &EnumChange,
    column: &EnumColumn,
    rows: Vec<Vec<Value>>,
    create: &str,
) -> Result<Vec<String>, EnumColumnError> {
    let reported: Vec<_> = rows.into_iter().filter_map(Reported::read).collect();
    let own = reported
        .iter()
        .find(|own| own.name.eq_ignore_ascii_case(&column.column))
        .ok_or_else(|| missing(column))?;
    let (name, found) = definition(create, &own.name)
        .filter(|(_, found)| found.set == column.set)
        .ok_or_else(|| EnumColumnError::Type {
            table: column.table.clone(),
            column: column.column.clone(),
            found: own.ty.clone(),
        })?;
    let between = change.rename.map(|(from, to)| column.between(from, to));

    if found.labels == column.after {
        return Ok(Vec::new());
    }

    let half = between.as_ref().is_some_and(|b| found.labels == *b);

    if !half && found.labels != column.before {
        return Err(EnumColumnError::Labels {
            table: column.table.clone(),
            column: column.column.clone(),
            expected: column
                .before
                .iter()
                .map(|label| (*label).to_owned())
                .collect(),
            found: found.labels,
        });
    }

    let widest = between.as_deref().unwrap_or(&column.after);

    if column.set && widest.len() > SET_LABELS {
        let added = widest.iter().find(|label| !column.before.contains(label));

        return Err(EnumColumnError::Full {
            table: column.table.clone(),
            column: column.column.clone(),
            label: added.copied().unwrap_or_default().to_owned(),
        });
    }

    let rest = change.rename.map_or_else(
        || found.rest.to_owned(),
        |(from, to)| renamed_default(found.rest, from, to, column.set),
    );
    let modify = |labels: &[&str]| {
        let labels: Vec<_> = labels.iter().map(|label| literal(label)).collect();

        format!(
            "ALTER TABLE {} MODIFY COLUMN {name} {}({}){rest}",
            column.table_name('`'),
            if column.set { "set" } else { "enum" },
            labels.join(",")
        )
    };
    let mut statements = Vec::with_capacity(3);

    if let (Some((from, to)), Some(between)) = (change.rename, &between) {
        if !half {
            statements.push(modify(between));
        }

        if !own.is_generated() {
            statements.push(update(column, (from, to), between, &reported));
        }
    }

    statements.push(modify(&column.after));

    Ok(statements)
}

/// The refusal of a column that isn't there.
pub fn missing(column: &EnumColumn) -> EnumColumnError {
    EnumColumnError::Missing {
        table: column.table.clone(),
        column: column.column.clone(),
    }
}

/// The `UPDATE` that renames a label in the rows, once `column` has the
/// `labels` with both. It keeps the timestamps the server would set.
fn update(
    column: &EnumColumn,
    (from, to): (&str, &str),
    labels: &[&str],
    reported: &[Reported],
) -> String {
    let own = quote(&column.column, '`');
    let (mut assignments, rows) = column.set_bits(from, to, labels).unwrap_or_else(|| {
        (
            format!("{own} = {}", literal(to)),
            format!("{own} = {}", literal(from)),
        )
    });

    for other in reported.iter().filter(|other| other.follows_updates()) {
        let name = quote(&other.name, '`');

        assignments.push_str(&format!(", {name} = {name}"));
    }

    format!(
        "UPDATE {} SET {assignments} WHERE {rows}",
        column.table_name('`')
    )
}

/// The quoted name and the type of the column `name`, from its line in the
/// `CREATE TABLE` the server reports, which writes each column on its own
/// and escapes line breaks.
fn definition<'c>(create: &'c str, name: &str) -> Option<(&'c str, Labelled<'c>)> {
    create.lines().map(str::trim_start).find_map(|line| {
        let (ident, rest) = quoted(line)?;

        if ident != name {
            return None;
        }

        let own = &line[..line.len() - rest.len()];
        let mut found = labels::parse(rest.trim_start())?;

        found.rest = found.rest.strip_suffix(',').unwrap_or(found.rest);

        Some((own, found))
    })
}

/// `rest` of a definition with the label `from` in its default replaced by
/// `to`. The default is the first literal, before any comment, written as
/// `DEFAULT 'a'` or `DEFAULT (_utf8mb4'a')`; another expression is kept.
fn renamed_default(rest: &str, from: &str, to: &str, set: bool) -> String {
    let unchanged = || rest.to_owned();
    let Some(at) = rest.find('\'') else {
        return unchanged();
    };
    let (before, input) = rest.split_at(at);
    let plain = before.ends_with(" DEFAULT ");
    let expression = before
        .rsplit_once(" DEFAULT (")
        .is_some_and(|(_, set)| set.is_empty() || (set.starts_with('_') && !set.contains(' ')));
    let Some((default, after)) =
        labels::literal(input).filter(|(_, after)| plain || (expression && after.starts_with(')')))
    else {
        return unchanged();
    };
    let default = if set {
        let labels: Vec<_> = default
            .split(',')
            .map(|label| if label == from { to } else { label })
            .collect();

        labels.join(",")
    } else if default == from {
        to.to_owned()
    } else {
        default
    };

    format!("{before}{}{after}", literal(&default))
}

/// `text` as a literal where a backslash escapes.
fn literal(text: &str) -> String {
    format!("'{}'", text.replace('\\', r"\\").replace('\'', "''"))
}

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
            io.state()
                .user_state()
                .map_err(|state| Error::Database(state.into()))?;

            let mut statements = Vec::new();
            let mut keys = Vec::new();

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
                return Err(refused(super::enums::missing(column)));
            }

            let create = query(io, &super::enums::show_create(column), &[], &[SqlType::Text; 2])
                $($await)*?;
            let create = text(single(create, "table definition")?.swap_remove(1)).unwrap_or_default();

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

pub(super) use enum_steps;

#[cfg(test)]
mod tests;
