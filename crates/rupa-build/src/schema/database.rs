//! Generating from a database the build script migrated.

use rupa_migrate::{Catalog, DatabaseSchema, Folder, MigrationInfo};

use super::SchemaOptions;
use super::declared::Declared;
use super::source::{generate, write};
use crate::{Error, Migrations, out};

/// The types of a database the build script set up and migrated, from
/// [`Migrations::from_database`].
///
/// This handles every kind of migration, scripted ones included, because
/// the database ran them. The migrations live in another crate, since a
/// build script can't use the crate it builds.
#[derive(Debug, Clone)]
#[non_exhaustive]
#[must_use]
pub struct DatabaseMigrations {
    stream: String,
    schema: DatabaseSchema,
    options: Option<SchemaOptions>,
    declared: Declared,
    warnings: Vec<String>,
}

impl Migrations {
    /// Generates the types of `schema`, as `read_schema` read it from a
    /// database the build script set up and migrated, for
    /// `rupa::include_schema!(stream)`:
    ///
    /// ```ignore
    /// // build.rs
    /// let mut session = /* the driver's migration session, on a database this script set up */;
    /// apply(&mut session, &db::migrations::catalog()?)?;
    /// let schema = read_schema(&mut session)?;
    /// rupa_build::Migrations::from_database("primary", schema).compile()?;
    /// ```
    pub fn from_database(stream: impl Into<String>, schema: DatabaseSchema) -> DatabaseMigrations {
        DatabaseMigrations {
            stream: stream.into(),
            schema,
            options: None,
            declared: Declared::default(),
            warnings: Vec::new(),
        }
    }
}

impl DatabaseMigrations {
    /// Generates with `options` instead of `SchemaOptions::new` of the
    /// schema's engine. Options for another engine fail the build.
    pub fn schema(mut self, options: SchemaOptions) -> Self {
        self.options = Some(options);

        self
    }

    /// Takes from `catalog`, whose migrations the database ran, what the
    /// database doesn't keep: the enums its plans declare, which SQLite
    /// keeps as text and integers. A column the plans give an enum, but the
    /// database no longer has as they made it, is reported with a
    /// `cargo::warning`.
    pub fn attributes_from<M: MigrationInfo>(mut self, catalog: &Catalog<'_, M>) -> Self {
        let enums = Folder::followed_enums(self.schema.engine, catalog);
        let (declared, warnings) = Declared::apply(enums, &mut self.schema);

        self.declared = declared;
        self.warnings = warnings;

        self
    }

    /// The warnings of [`attributes_from`](Self::attributes_from).
    #[cfg(test)]
    pub(super) fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// Writes the types into `OUT_DIR`.
    ///
    /// Failures are also reported as `cargo::error` so Cargo shows the
    /// readable message even when the build script returns the error from
    /// `main`.
    pub fn compile(self) -> Result<(), Error> {
        out::report(|| {
            for warning in &self.warnings {
                out::warn(warning);
            }

            write(&self.stream, &self.generate()?)
        })
    }

    pub(super) fn generate(&self) -> Result<String, Error> {
        let default = SchemaOptions::new(self.schema.engine);
        let options = self.options.as_ref().unwrap_or(&default);

        out::check_stream(&self.stream)?;

        Ok(generate(&self.schema, options, &self.declared)?)
    }
}
