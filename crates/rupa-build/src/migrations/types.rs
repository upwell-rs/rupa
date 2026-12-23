//! Generating, besides the catalog, the types a directory's migrations leave
//! behind.

use std::borrow::Cow;
use std::path::Path;

use rupa_migrate::SchemaEffect;

use super::Migrations;
use super::discover::{Artifact, Body};
use crate::out;
use crate::schema::{self, Migration, MigrationBody};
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

/// Writes the types `artifacts` of `stream`, found in `dir`, leave behind.
pub(super) fn write(
    stream: &str,
    dir: &Path,
    artifacts: &[Artifact],
    options: &SchemaOptions,
) -> Result<(), Error> {
    let (source, warnings) = generate(dir, artifacts, options)?;

    for warning in &warnings {
        out::warn(warning);
    }

    schema::write(stream, &source)
}

/// The source of the types `artifacts`, found in `dir`, leave behind, and
/// the warnings generating them.
pub(crate) fn generate(
    dir: &Path,
    artifacts: &[Artifact],
    options: &SchemaOptions,
) -> Result<(String, Vec<String>), Error> {
    let history: Vec<Migration<'_>> = artifacts
        .iter()
        .map(|artifact| migration(dir, artifact))
        .collect();

    Ok(schema::from_history(&history, options)?)
}

/// What can be read of `artifact`, found in `dir`.
fn migration<'a>(dir: &Path, artifact: &'a Artifact) -> Migration<'a> {
    let (file, body) = match &artifact.body {
        Body::Sql { up, first_line, .. } => (
            &up.path,
            MigrationBody::Script {
                first_line: *first_line,
                sql: &up.contents,
            },
        ),
        Body::Rust { source, kind, .. } if kind.planned => (source, MigrationBody::PlannedRust),
        Body::Rust { source, .. } => (source, MigrationBody::Scripted),
    };
    let subdir = match artifact.snapshot && !dir.join(file).exists() {
        true => "snapshots",
        false => "",
    };

    Migration {
        version: artifact.version,
        snapshot: artifact.snapshot,
        name: Cow::Owned(dir.join(subdir).join(file).display().to_string()),
        body: match artifact.schema {
            SchemaEffect::None => MigrationBody::Skipped,
            _ => body,
        },
    }
}
