//! Generating from the catalog of another crate, which its build script
//! reads with every plan already built.

use std::borrow::Cow;

use rupa_migrate::{Catalog, CatalogEntry, MigrationInfo, SchemaEffect};

use super::history::{Body, Migration};
use super::source::{compile, from_history};
use super::warning::Warning;
use super::{SchemaError, SchemaOptions};
use crate::{Error, Migrations, out};

/// The types a catalog's migrations leave behind, from
/// [`Migrations::from_catalog`].
#[derive(Debug, Clone)]
#[non_exhaustive]
#[must_use]
pub struct CatalogMigrations<'c> {
    stream: &'c str,
    entries: Vec<&'c CatalogEntry>,
    options: Option<SchemaOptions>,
}

impl Migrations {
    /// Generates the types that the SQL and planned migrations of `catalog`
    /// leave behind, without a database, for
    /// `rupa::include_schema!(stream)` of the catalog's stream. The catalog
    /// lives in another crate, which this build script depends on, and no
    /// catalog is written:
    ///
    /// ```ignore
    /// // build.rs
    /// rupa_build::Migrations::from_catalog(&db::migrations::catalog()?)
    ///     .schema(rupa_build::SchemaOptions::new(rupa_build::Engine::Postgres))
    ///     .compile()?;
    /// ```
    ///
    /// Folding starts from the newest snapshot with a plan. A scripted
    /// migration needs `rupa: { schema: none }` in its header.
    ///
    /// The documentation and attributes `schema_change!` gives tables, columns
    /// and types are those of the generated ones; `SchemaOptions` come after
    /// them, and win where both name a table's capabilities.
    ///
    /// The variants of an enum in a set column keep the bits the rows have:
    /// the discriminants of the enum the plans name, or else the order the
    /// labels were added in. Generating fails if PostgreSQL or SQLite stores
    /// bits that the migrations contradict or don't tell.
    pub fn from_catalog<'c, M: MigrationInfo>(
        catalog: &'c Catalog<'_, M>,
    ) -> CatalogMigrations<'c> {
        CatalogMigrations {
            stream: catalog.stream(),
            entries: catalog.entries().collect(),
            options: None,
        }
    }
}

impl CatalogMigrations<'_> {
    /// Generates with `options`, whose engine the migrations are folded
    /// for. It is required.
    pub fn schema(mut self, options: SchemaOptions) -> Self {
        self.options = Some(options);

        self
    }

    /// Writes the types into `OUT_DIR`.
    ///
    /// Failures are also reported as `cargo::error` so Cargo shows the
    /// readable message even when the build script returns the error from
    /// `main`.
    pub fn compile(self) -> Result<(), Error> {
        out::report(|| compile(self.stream, |warnings| self.generate(warnings)))
    }

    /// The source of the types.
    pub(super) fn generate(&self, warnings: &mut Vec<Warning>) -> Result<String, Error> {
        out::check_stream(self.stream)?;

        let options = self.options.as_ref().ok_or(SchemaError::CatalogOptions)?;
        let history: Vec<Migration<'_>> = self.entries.iter().copied().map(migration).collect();

        Ok(from_history(&history, options, warnings)?)
    }
}

/// What can be read of the catalog's `entry`.
fn migration(entry: &CatalogEntry) -> Migration<'_> {
    let body = match &entry.plan {
        _ if entry.schema_effect == SchemaEffect::None => Body::Skipped,
        Some(plan) => Body::Plan(plan, entry.entity_attributes),
        None => Body::Scripted,
    };

    Migration {
        version: entry.version,
        kind: entry.metadata.kind,
        name: entry.source.map_or_else(
            || Cow::Owned(format!("migration {}", entry.version)),
            Cow::Borrowed,
        ),
        body,
    }
}
