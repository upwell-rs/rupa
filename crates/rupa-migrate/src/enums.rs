//! What a step on an enum changes on MySQL and SQLite, which have no enum
//! types: the columns of the enum, as the plans before the step left them.

use rupa_core::DialectId;

use crate::quote::{identifier, literal};

/// What adding or renaming a label of an enum changes in the columns of it.
/// A runner works it out from the catalog's plans and gives it to its
/// session.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumChange {
    /// Every column of the enum, and of sets of it.
    pub columns: Vec<EnumColumn>,
    /// The renamed label, unless the step adds one.
    pub rename: Option<LabelRename>,
}

/// A label of an enum that takes another name.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LabelRename {
    /// The label the rows have before the step.
    pub from: &'static str,
    /// The label they have after it.
    pub to: &'static str,
}

/// How a column holds an enum.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnumColumnKind {
    /// One label: MySQL's `ENUM`, text on SQLite.
    Enum,
    /// Any number of labels: MySQL's `SET`, a bit for each on SQLite.
    Set,
}

/// A column of an enum, or of a set of it, that a step changes.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumColumn {
    /// The schema of its table, if the plans name one.
    pub schema: Option<String>,
    /// Its table.
    pub table: String,
    /// The column.
    pub column: String,
    /// Whether it holds the enum or a set of it.
    pub kind: EnumColumnKind,
    /// The labels the plans before the step leave it with.
    pub before: Vec<&'static str>,
    /// The labels it has after the step.
    pub after: Vec<&'static str>,
}

/// Why a step on an enum can't change a column of it, on an engine without
/// enum types.
#[must_use]
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EnumColumnError {
    /// The database doesn't have the column.
    #[error("the enum's column {column:?} of table {table:?} doesn't exist")]
    Missing {
        /// The table.
        table: String,
        /// The column.
        column: String,
    },
    /// The column has other labels than the plans give it.
    #[error(
        "the enum's column {column:?} of table {table:?} should have the labels {expected:?}, but has {found:?}"
    )]
    Labels {
        /// The table.
        table: String,
        /// The column.
        column: String,
        /// The labels the plans give it, in order.
        expected: Vec<String>,
        /// The labels it has, in order.
        found: Vec<String>,
    },
    /// The column isn't an `ENUM` or a `SET`, as the plans say it is.
    #[error("the enum's column {column:?} of table {table:?} is declared {found:?}")]
    Type {
        /// The table.
        table: String,
        /// The column.
        column: String,
        /// How the server declares it.
        found: String,
    },
    /// The server describes a column of the table in a way rupa can't read.
    #[error("can't read how the server describes the columns of table {table:?}")]
    Description {
        /// The table.
        table: String,
    },
    /// MySQL's `CREATE TABLE` of the table holds no definition of the column
    /// that rupa can read, and the column is restated from it.
    #[error("can't read the definition of the enum's column {column:?} of table {table:?}")]
    Definition {
        /// The table.
        table: String,
        /// The column.
        column: String,
    },
    /// The step names a label that the column doesn't have.
    #[error("the enum's column {column:?} of table {table:?} has no label {label:?}")]
    Unknown {
        /// The table.
        table: String,
        /// The column.
        column: String,
        /// The label.
        label: String,
    },
    /// A MySQL `SET` holds 64 labels, and the step needs one more. Renaming
    /// one takes both the old and the new label for a while.
    #[error("the set {column:?} of table {table:?} has no room for the label {label:?}")]
    Full {
        /// The table.
        table: String,
        /// The column.
        column: String,
        /// The new label.
        label: String,
    },
    /// The column's default is the label to rename, and SQLite can't change
    /// a default.
    #[error(
        "can't rename the label {label:?}: it is the default of column {column:?} of table {table:?}, which SQLite can't change"
    )]
    Default {
        /// The table.
        table: String,
        /// The column.
        column: String,
        /// The label.
        label: String,
    },
}

impl EnumChange {
    /// The statements that make the change on `dialect`, as a preview shows
    /// them. Those that restate a MySQL column end in `...` where apply puts
    /// the rest of its definition, which only the server knows; such a
    /// statement is no SQL, so it can't be mistaken for a whole one.
    pub(crate) fn preview(&self, dialect: DialectId) -> String {
        let statements: Vec<_> = self
            .columns
            .iter()
            .flat_map(|column| match dialect {
                DialectId::Sqlite => self.sqlite_rename(column).into_iter().collect(),
                _ => self.restated(
                    column,
                    &column.before,
                    |labels| {
                        let name = identifier(&column.column, dialect);

                        column.modify(&name, labels, " ...")
                    },
                    |rename, labels| Some(column.update(rename, labels, dialect, [])),
                ),
            })
            .collect();

        statements.join(";\n")
    }

    /// The statements that take a MySQL `column` from the labels it `has` to
    /// the ones after the step; none if it has them. `modify` writes the
    /// statement that gives it labels, and `update` the one that renames a
    /// label in its rows, which happens while it has both.
    pub(crate) fn restated<L: PartialEq<&'static str>>(
        &self,
        column: &EnumColumn,
        has: &[L],
        modify: impl Fn(&[&str]) -> String,
        update: impl Fn(LabelRename, &[&str]) -> Option<String>,
    ) -> Vec<String> {
        let mut statements = Vec::with_capacity(3);

        if *has == *column.after {
            return statements;
        }

        if let Some(rename) = self.rename {
            let between = column.between(rename);

            if *has != *between {
                statements.push(modify(&between));
            }

            statements.extend(update(rename, &between));
        }

        statements.push(modify(&column.after));

        statements
    }

    /// The `UPDATE` that renames a label in the rows of `column` on SQLite.
    /// A set keeps the positions of its labels, which stay.
    pub(crate) fn sqlite_rename(&self, column: &EnumColumn) -> Option<String> {
        let rename = self
            .rename
            .filter(|_| column.kind == EnumColumnKind::Enum)?;

        Some(column.update(rename, &column.before, DialectId::Sqlite, []))
    }
}

impl EnumColumnKind {
    /// The type's name on MySQL.
    pub(crate) fn keyword(self) -> &'static str {
        match self {
            Self::Enum => "enum",
            Self::Set => "set",
        }
    }
}

impl EnumColumn {
    /// The labels while the rows still have the old label and soon have the
    /// new one.
    pub(crate) fn between(&self, rename: LabelRename) -> Vec<&'static str> {
        let mut labels = self.before.clone();

        if !labels.contains(&rename.to)
            && let Some(at) = labels.iter().position(|label| *label == rename.from)
        {
            labels.insert(at + 1, rename.to);
        }

        labels
    }

    /// The refusal of a column that isn't there.
    #[cfg(feature = "protocol")]
    pub(crate) fn missing(&self) -> EnumColumnError {
        EnumColumnError::Missing {
            table: self.table.clone(),
            column: self.column.clone(),
        }
    }

    /// The refusal of a column whose definition can't be read.
    #[cfg(feature = "protocol")]
    pub(crate) fn unreadable(&self) -> EnumColumnError {
        EnumColumnError::Definition {
            table: self.table.clone(),
            column: self.column.clone(),
        }
    }

    /// The table's name with its schema, quoted for `dialect`.
    pub(crate) fn table_name(&self, dialect: DialectId) -> String {
        let table = identifier(&self.table, dialect);

        match &self.schema {
            Some(schema) => format!("{}.{table}", identifier(schema, dialect)),
            None => table,
        }
    }

    /// The `UPDATE` that renames a label in the rows, once the column has
    /// `labels`. The columns `kept` are set to themselves, so that the
    /// server doesn't set them.
    pub(crate) fn update<'n>(
        &self,
        rename: LabelRename,
        labels: &[&str],
        dialect: DialectId,
        kept: impl IntoIterator<Item = &'n str>,
    ) -> String {
        let (value, rows) = self.replacement(rename, labels, dialect);
        let mut assignments = vec![format!("{} = {value}", identifier(&self.column, dialect))];

        assignments.extend(kept.into_iter().map(|name| {
            let name = identifier(name, dialect);

            format!("{name} = {name}")
        }));

        format!(
            "UPDATE {} SET {} WHERE {rows}",
            self.table_name(dialect),
            assignments.join(", ")
        )
    }

    /// The new value of the rows that have the old label, and the condition
    /// they meet. A label of a set is the bit at its position in `labels`,
    /// so no other label is touched.
    fn replacement(
        &self,
        rename: LabelRename,
        labels: &[&str],
        dialect: DialectId,
    ) -> (String, String) {
        let column = identifier(&self.column, dialect);
        let bit = |label| {
            labels
                .iter()
                .position(|own| *own == label)
                .and_then(|at| 1_u64.checked_shl(u32::try_from(at).ok()?))
                .unwrap_or_default()
        };

        match self.kind {
            EnumColumnKind::Enum => (
                literal(rename.to, dialect),
                format!("{column} = {}", literal(rename.from, dialect)),
            ),
            EnumColumnKind::Set => {
                let (old, new) = (bit(rename.from), bit(rename.to));

                (
                    format!("({column} & ~{old}) | {new}"),
                    format!("{column} & {old}"),
                )
            }
        }
    }

    /// The MySQL statement that gives the column `labels`: `name` is its
    /// quoted name, and `rest` what follows the type.
    pub(crate) fn modify(&self, name: &str, labels: &[&str], rest: &str) -> String {
        let labels: Vec<_> = labels
            .iter()
            .map(|label| literal(label, DialectId::MySql))
            .collect();

        format!(
            "ALTER TABLE {} MODIFY COLUMN {name} {}({}){rest}",
            self.table_name(DialectId::MySql),
            self.kind.keyword(),
            labels.join(",")
        )
    }
}
