//! What a step on an enum changes on MySQL and SQLite, which have no enum
//! types: the columns of the enum, as the plans before the step left them.

use std::borrow::Cow;

use rupa_core::DialectId;

/// What adding or renaming a label of an enum changes in the columns of it.
/// A runner works it out from the catalog's plans and gives it to its
/// session.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumChange {
    /// Every column of the enum, and of sets of it.
    pub columns: Vec<EnumColumn>,
    /// The old and the new label, if one is renamed.
    pub rename: Option<(&'static str, &'static str)>,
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
    /// Whether it holds a set of the enum.
    pub set: bool,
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
    /// them. MySQL's restate a column from the definition the server
    /// reports, which only the server knows.
    pub(crate) fn preview(&self, dialect: DialectId) -> String {
        let mut statements = Vec::new();

        for column in &self.columns {
            if dialect == DialectId::Sqlite {
                statements.extend(self.sqlite_rename(column));

                continue;
            }

            if column.before == column.after {
                continue;
            }

            if let Some((from, to)) = self.rename {
                let between = column.between(from, to);

                statements.push(column.modify(&between));
                statements.push(column.set_bits(from, to, &between).map_or_else(
                    || column.rename(from, to, '`'),
                    |(assignment, rows)| {
                        format!(
                            "UPDATE {} SET {assignment} WHERE {rows}",
                            column.table_name('`')
                        )
                    },
                ));
            }

            statements.push(column.modify(&column.after));
        }

        statements.join(";\n")
    }

    /// The `UPDATE` that renames a label in the rows of `column` on SQLite.
    /// A set keeps the positions of its labels, which stay.
    pub(crate) fn sqlite_rename(&self, column: &EnumColumn) -> Option<String> {
        let (from, to) = self.rename.filter(|_| !column.set)?;

        Some(column.rename(from, to, '"'))
    }
}

impl EnumColumn {
    /// The labels while the rows still have `from` and soon have `to`.
    pub(crate) fn between(&self, from: &str, to: &'static str) -> Vec<&'static str> {
        let mut labels = self.before.clone();

        if !labels.contains(&to)
            && let Some(at) = labels.iter().position(|label| *label == from)
        {
            labels.insert(at + 1, to);
        }

        labels
    }

    /// For a MySQL `SET` of `labels`, the assignment that replaces `from` by
    /// `to`, and the condition of the rows that have it. Each label is the
    /// bit at its position, so no other label is touched.
    pub(crate) fn set_bits(
        &self,
        from: &str,
        to: &str,
        labels: &[&str],
    ) -> Option<(String, String)> {
        let bit = |label| {
            let at = labels.iter().position(|own| *own == label)?;

            1_u64.checked_shl(u32::try_from(at).ok()?)
        };
        let (old, new) = (bit(from)?, bit(to)?);
        let column = quote(&self.column, '`');

        self.set.then(|| {
            (
                format!("{column} = ({column} & ~{old}) | {new}"),
                format!("{column} & {old}"),
            )
        })
    }

    /// The `UPDATE` that renames a label in the rows, with names in `mark`
    /// quotes.
    fn rename(&self, from: &str, to: &str, mark: char) -> String {
        let column = quote(&self.column, mark);

        format!(
            "UPDATE {} SET {column} = {} WHERE {column} = {}",
            self.table_name(mark),
            literal(to),
            literal(from)
        )
    }

    /// The table's name with its schema, in `mark` quotes.
    pub(crate) fn table_name(&self, mark: char) -> String {
        let table = quote(&self.table, mark);

        match &self.schema {
            Some(schema) => format!("{}.{table}", quote(schema, mark)),
            None => table,
        }
    }

    /// The preview of the `MODIFY COLUMN` that gives the column `labels`.
    fn modify(&self, labels: &[&str]) -> String {
        let labels: Vec<_> = labels.iter().map(|label| literal(label)).collect();
        let kind = if self.set { "SET" } else { "ENUM" };

        format!(
            "ALTER TABLE {} MODIFY COLUMN {} {kind}({}) /* and the rest of its definition */",
            self.table_name('`'),
            quote(&self.column, '`'),
            labels.join(", ")
        )
    }
}

/// `name` as an identifier in `mark` quotes.
pub(crate) fn quote(name: &str, mark: char) -> String {
    let doubled: Cow<'_, str> = if name.contains(mark) {
        name.replace(mark, &format!("{mark}{mark}")).into()
    } else {
        name.into()
    };

    format!("{mark}{doubled}{mark}")
}

/// `text` as a string literal of standard SQL, where only a quote is
/// special.
pub(crate) fn literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}
