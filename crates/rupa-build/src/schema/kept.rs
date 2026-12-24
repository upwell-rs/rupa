//! The tables the options keep and their columns that aren't skipped,
//! once skipped columns are found to be no key's and to take no other
//! option.

use rupa_migrate::{DatabaseColumn, DatabaseSchema};

use super::{ColumnOptions, SchemaError, SchemaOptions};

/// The tables the options keep, and their columns that aren't skipped.
pub(super) struct Kept<'a> {
    schema: &'a DatabaseSchema,
    options: &'a SchemaOptions,
    labels: &'a [String],
}

/// A column of a kept table that isn't skipped.
#[derive(Debug, Clone, Copy)]
pub(super) struct KeptColumn<'a> {
    /// How the options name the column's table.
    pub(super) label: &'a str,
    pub(super) column: &'a DatabaseColumn,
    /// The Rust type [`ColumnOptions::ty`] gives the column, if it gives one.
    pub(super) given: Option<&'a str>,
}

impl KeptColumn<'_> {
    /// `table.column`, as the options name the column.
    pub(super) fn key(&self) -> String {
        format!("{}.{}", self.label, self.column.name)
    }
}

impl<'a> Kept<'a> {
    /// The tables of `schema`, which `labels` name, that `options` keep,
    /// once the columns they skip are found to be no key's and to be given
    /// no other option.
    pub(super) fn new(
        schema: &'a DatabaseSchema,
        options: &'a SchemaOptions,
        labels: &'a [String],
    ) -> Result<Self, SchemaError> {
        for (label, table_options) in &options.tables {
            let Some(table) = labels
                .iter()
                .position(|known| known == label)
                .map(|at| &schema.tables[at])
            else {
                continue;
            };

            for (column, column_options) in table_options.columns.iter().filter(|(_, c)| c.skip) {
                let other = column_options.name.is_some()
                    || column_options.ty.is_some()
                    || column_options.generated.is_some()
                    || !column_options.attributes.is_empty();

                if table.primary_key.contains(column) {
                    return Err(SchemaError::SkippedId {
                        table: label.clone(),
                        column: column.clone(),
                    });
                }

                if other {
                    return Err(SchemaError::SkippedColumn {
                        table: label.clone(),
                        column: column.clone(),
                    });
                }
            }
        }

        Ok(Self {
            schema,
            options,
            labels,
        })
    }

    /// The columns of the kept tables that aren't skipped.
    pub(super) fn columns(&self) -> impl Iterator<Item = KeptColumn<'a>> + '_ {
        self.schema
            .tables
            .iter()
            .zip(self.labels)
            .filter(|(_, label)| !self.options.skip.contains(label))
            .flat_map(move |(table, label)| {
                table.columns.iter().filter_map(move |column| {
                    let options = self.column_options(label, &column.name);

                    match options.is_some_and(|options| options.skip) {
                        true => None,
                        false => Some(KeptColumn {
                            label,
                            column,
                            given: options.and_then(|options| options.ty.as_deref()),
                        }),
                    }
                })
            })
    }

    /// Refuses `column` of `table` unless it exists and is kept.
    pub(super) fn check_column(&self, table: &str, column: &str) -> Result<(), SchemaError> {
        let named = || (table.to_owned(), column.to_owned());
        let Some(at) = self.labels.iter().position(|label| label == table) else {
            return Err(SchemaError::UnknownTable(table.to_owned()));
        };

        if self.options.skip.iter().any(|skipped| skipped == table) {
            return Err(SchemaError::SkippedTable(table.to_owned()));
        }

        if !self.schema.tables[at]
            .columns
            .iter()
            .any(|c| c.name == column)
        {
            let (table, column) = named();

            return Err(SchemaError::UnknownColumn { table, column });
        }

        if self
            .column_options(table, column)
            .is_some_and(|options| options.skip)
        {
            let (table, column) = named();

            return Err(SchemaError::SkippedColumn { table, column });
        }

        Ok(())
    }

    /// The options of `column` of `table`, if the options give it any.
    fn column_options(&self, table: &str, column: &str) -> Option<&'a ColumnOptions> {
        self.options
            .tables
            .iter()
            .find(|(label, _)| label == table)
            .and_then(|(_, options)| options.columns.iter().find(|(name, _)| name == column))
            .map(|(_, options)| options)
    }
}
