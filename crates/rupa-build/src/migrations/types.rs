//! Generating, besides the catalog, the types a directory's migrations leave
//! behind.

use rupa_migrate::{MigrationKind, SchemaEffect};

use super::Migrations;
use super::discover::{Artifact, Body};
use crate::schema::{self, Lowered, Migration, MigrationBody, Unknown, Warning};
use crate::{Error, SchemaError, SchemaOptions};

impl Migrations {
    /// Also generates the types the migrations leave behind, with
    /// `options`, for `rupa::include_schema!(stream)`. No database is
    /// needed: the SQL of `.sql` migrations is read.
    ///
    /// A `rupa::schema_change!` is read too. Any other planned Rust migration
    /// fails the build unless [`SchemaOptions::planned`] says to ignore it,
    /// since the crate's build script can't run its plan. A scripted one needs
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
    let changes = artifacts
        .iter()
        .map(change)
        .collect::<Result<Vec<_>, _>>()?;
    let history: Vec<Migration<'_>> = artifacts
        .iter()
        .zip(&changes)
        .map(|(artifact, change)| migration(artifact, change.as_ref()))
        .collect();

    Ok(schema::from_history(&history, options, warnings)?)
}

/// The steps of `artifact`, if `schema_change!` declares it and its header
/// doesn't leave it out.
fn change(artifact: &Artifact) -> Result<Option<Lowered>, SchemaError> {
    let Body::Rust {
        change: Some(change),
        ..
    } = &artifact.body
    else {
        return Ok(None);
    };

    if artifact.schema == SchemaEffect::None {
        return Ok(None);
    }

    schema::lower(change)
        .map(Some)
        .map_err(|Unknown(part)| SchemaError::UnknownStep {
            migration: artifact.file.to_string_lossy().into_owned(),
            part,
        })
}

/// What can be read of `artifact`, whose steps are `change`.
fn migration<'a>(artifact: &'a Artifact, change: Option<&'a Lowered>) -> Migration<'a> {
    let body = match &artifact.body {
        _ if artifact.schema == SchemaEffect::None => MigrationBody::Skipped,
        Body::Sql { up, first_line, .. } => MigrationBody::Script {
            first_line: *first_line,
            sql: &up.contents,
        },
        Body::Rust { .. } if let Some(change) = change => {
            MigrationBody::Steps(&change.plan, &change.attributes, &change.places)
        }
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
