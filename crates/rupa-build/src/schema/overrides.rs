//! The Rust types options set for columns and attributes, which come
//! before the type the schema gives them: [`ColumnOptions::ty`], then
//! [`SchemaOptions::database_type`].
//!
//! Every place that asks which type a column or attribute gets asks
//! [`Overrides::of`], so the generated fields, the enums made for MySQL
//! columns and the "Used by" docs agree.
//!
//! [`ColumnOptions::ty`]: super::ColumnOptions::ty
//! [`SchemaOptions::database_type`]: super::SchemaOptions::database_type

use super::kept::KeptColumn;
use super::text::Site;
use super::{SchemaError, SchemaOptions, text};

/// The options' database types, each with its Rust type parsed.
pub(super) struct Overrides<'a> {
    database_types: Vec<(&'a str, String)>,
}

/// A Rust type the options set for a column or attribute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Override<'o> {
    /// The column's [`ColumnOptions::ty`](super::ColumnOptions::ty), as
    /// written.
    Given(&'o str),
    /// The [`SchemaOptions::database_type`](super::SchemaOptions::database_type)
    /// of its declared type, parsed.
    DatabaseType(&'o str),
}

impl<'a> Overrides<'a> {
    /// The database types of `options`, once each Rust type is found to
    /// parse.
    pub(super) fn new(options: &'a SchemaOptions) -> Result<Self, SchemaError> {
        let database_types = options
            .database_types
            .iter()
            .map(|(declared, rust)| {
                let site = Site::database_type("SchemaOptions::database_type", declared);

                Ok((declared.as_str(), text::rust_type(site, rust)?))
            })
            .collect::<Result<_, SchemaError>>()?;

        Ok(Self { database_types })
    }

    /// The type the options set for a column or attribute of the declared
    /// type `declared`, whose column options give it `given`: `given`
    /// first, then the database type of `declared`.
    pub(super) fn of<'o>(&'o self, given: Option<&'o str>, declared: &str) -> Option<Override<'o>> {
        given.map(Override::Given).or_else(|| {
            self.database_types
                .iter()
                .find(|(given, _)| given.eq_ignore_ascii_case(declared))
                .map(|(_, rust)| Override::DatabaseType(rust.as_str()))
        })
    }

    /// The type the options set for the kept column `kept`.
    pub(super) fn of_column<'o>(&'o self, kept: KeptColumn<'o>) -> Option<Override<'o>> {
        self.of(kept.given, &kept.column.declared)
    }
}
