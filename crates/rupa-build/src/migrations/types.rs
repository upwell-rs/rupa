//! Generating, besides the catalog, the types a directory's migrations leave
//! behind.

use rupa_migrate::{MigrationKind, SchemaEffect};

use super::Migrations;
use super::discover::{Artifact, Body};
use crate::schema::{self, Migration, MigrationBody, Warning};
use crate::{Error, SchemaOptions};

impl Migrations {
    /// Also generates the types the migrations leave behind, with
    /// `options`, for `rupa::include_schema!(stream)`. No database is
    /// needed: the SQL of `.sql` migrations is read.
    ///
    /// A planned Rust migration fails the build unless
    /// [`SchemaOptions::planned`] says to ignore it, since the crate's build
    /// script can't run its plan. A scripted one needs
    /// `rupa: { schema: none }` in its header. Folding starts from the
    /// newest SQL snapshot.
    pub fn schema(mut self, options: SchemaOptions) -> Self {
        self.options = Some(options);

        self
    }
}

/// Writes the types `artifacts` of `stream` leave behind.
pub(super) fn write(
    stream: &str,
    artifacts: &[Artifact],
    options: &SchemaOptions,
) -> Result<(), Error> {
    schema::compile(stream, |warnings| generate(artifacts, options, warnings))
}

/// The source of the types `artifacts` leave behind.
pub(crate) fn generate(
    artifacts: &[Artifact],
    options: &SchemaOptions,
    warnings: &mut Vec<Warning>,
) -> Result<String, Error> {
    let history: Vec<Migration<'_>> = artifacts.iter().map(migration).collect();

    Ok(schema::from_history(&history, options, warnings)?)
}

/// What can be read of `artifact`.
fn migration(artifact: &Artifact) -> Migration<'_> {
    let body = match &artifact.body {
        _ if artifact.schema == SchemaEffect::None => MigrationBody::Skipped,
        Body::Sql { up, first_line, .. } => MigrationBody::Script {
            first_line: *first_line,
            sql: &up.contents,
        },
        Body::Rust { kind, .. } if kind.planned => MigrationBody::PlannedRust,
        Body::Rust { .. } => MigrationBody::Scripted,
    };

    Migration {
        version: artifact.version,
        kind: match artifact.snapshot {
            true => MigrationKind::Snapshot,
            false => MigrationKind::Incremental,
        },
        name: artifact.file.to_string_lossy(),
        body,
    }
}
