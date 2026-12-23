//! Folding a migration history into a schema: from the newest snapshot that
//! can be read, then every later incremental.

use std::borrow::Cow;

use rupa_migrate::{
    CoveredBody, DatabaseSchema, DeclaredAttributes, DeclaredEnum, Engine, EntityAttributes,
    FoldError, Folder, MigrationKind, Operation, Plan, UnnamedSet, Version,
};

use super::warning::Warning;
use super::{Planned, SchemaError};
use crate::SourcePosition;

/// One migration of a history, in version order.
#[derive(Debug)]
pub(crate) struct Migration<'a> {
    pub(crate) version: Version,
    pub(crate) kind: MigrationKind,
    /// How errors name it: its file, or its source.
    pub(crate) name: Cow<'a, str>,
    pub(crate) body: Body<'a>,
}

impl Migration<'_> {
    fn is_snapshot(&self) -> bool {
        self.kind == MigrationKind::Snapshot
    }
}

/// Where the parts of a `schema_change!` are written in its file.
#[derive(Debug)]
pub(crate) struct Places {
    /// Each operation of the plan.
    pub(crate) operations: Vec<SourcePosition>,
    /// The step of each attribute for generated code.
    pub(crate) attributes: Vec<SourcePosition>,
}

/// What can be read of a migration.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Body<'a> {
    /// A SQL file's script, which starts on `first_line` of it.
    Script { first_line: u32, sql: &'a str },
    /// The plan of a migration, and what it says of the generated code.
    Plan(&'a Plan, &'a [EntityAttributes]),
    /// The same of a `schema_change!`, read from its file, with where they
    /// are written in it.
    Steps(&'a Plan, &'a [EntityAttributes], &'a Places),
    /// A scripted migration's code.
    Scripted,
    /// A planned Rust migration of the crate that generates.
    PlannedRust,
    /// One its header says changes no table or type.
    Skipped,
}

impl Body<'_> {
    const fn is_readable(self) -> bool {
        matches!(self, Self::Script { .. } | Self::Plan(..) | Self::Steps(..))
    }
}

/// What a history leaves behind.
#[derive(Debug)]
pub(crate) struct Folded {
    pub(crate) schema: DatabaseSchema,
    pub(crate) enums: Vec<DeclaredEnum>,
    pub(crate) unnamed_sets: Vec<UnnamedSet>,
    pub(crate) attributes: Vec<DeclaredAttributes>,
}

/// The schema of `engine` the `history` leaves behind, `planned` deciding
/// what a planned Rust migration does.
pub(crate) fn fold(
    engine: Engine,
    planned: Planned,
    history: &[Migration<'_>],
    warnings: &mut Vec<Warning>,
) -> Result<Folded, SchemaError> {
    let base = history
        .iter()
        .filter(|migration| migration.is_snapshot() && migration.body.is_readable())
        .max_by_key(|migration| migration.version);
    let after = base.map(|base| base.version);
    let is_later = |migration: &&Migration<'_>| after.is_none_or(|after| migration.version > after);
    let mut reader = Reader {
        engine,
        planned,
        folder: Folder::new(engine),
        warnings,
    };

    uncovered(history, is_later)?;

    if let Some(base) = base {
        reader.read(base)?;
        cover(&mut reader.folder, base, history);
    }

    for migration in history
        .iter()
        .filter(|migration| !migration.is_snapshot() && is_later(migration))
    {
        reader.read(migration)?;
    }

    Ok(Folded {
        enums: reader.folder.declared_enums(),
        unnamed_sets: reader.folder.unnamed_sets(),
        attributes: reader.folder.take_declared_attributes(),
        schema: reader.folder.finish(),
    })
}

/// Takes from the migrations of `history` that `base`, the snapshot just
/// folded, covers what it doesn't tell of enums.
fn cover(folder: &mut Folder, base: &Migration<'_>, history: &[Migration<'_>]) {
    let snapshot = match base.body {
        Body::Plan(plan, _) | Body::Steps(plan, ..) => Some(plan),
        _ => None,
    };
    let covered = history
        .iter()
        .filter(|migration| !migration.is_snapshot() && migration.version <= base.version)
        .filter_map(|migration| {
            let body = match migration.body {
                Body::Script { sql, .. } => CoveredBody::Script(sql),
                Body::Plan(plan, attributes) | Body::Steps(plan, attributes, _) => {
                    CoveredBody::Plan(plan, attributes)
                }
                Body::Scripted | Body::PlannedRust => CoveredBody::Unread,
                Body::Skipped => return None,
            };

            Some((migration.name.as_ref(), body))
        });

    folder.cover(snapshot, covered);
}

/// Refuses a snapshot later than the base, which therefore can't be read,
/// if none of the migrations it covers are left.
fn uncovered<'h, 'a: 'h>(
    history: &'h [Migration<'a>],
    is_later: impl Fn(&&'h Migration<'a>) -> bool,
) -> Result<(), SchemaError> {
    let gone = history
        .iter()
        .filter(|migration| migration.is_snapshot() && !matches!(migration.body, Body::Skipped))
        .filter(&is_later)
        .find(|snapshot| {
            !history
                .iter()
                .any(|own| !own.is_snapshot() && own.version <= snapshot.version)
        });

    match gone {
        Some(snapshot) => Err(SchemaError::Uncovered {
            snapshot: snapshot.name.to_string(),
        }),
        None => Ok(()),
    }
}

/// The folding of a history.
struct Reader<'w> {
    engine: Engine,
    planned: Planned,
    folder: Folder,
    warnings: &'w mut Vec<Warning>,
}

impl Reader<'_> {
    fn read(&mut self, migration: &Migration<'_>) -> Result<(), SchemaError> {
        let name = migration.name.as_ref();
        let migration_name = || name.to_owned();

        match migration.body {
            Body::Script { first_line, sql } => self
                .folder
                .script(name, first_line, sql)
                .map_err(|error| SchemaError::Script(boxed(error))),
            Body::Plan(plan, attributes) => {
                self.check_natives(name, plan)?;
                self.folder
                    .plan_with(name, plan, attributes)
                    .map_err(|error| SchemaError::Catalog(boxed(error)))
            }
            Body::Steps(plan, attributes, places) => self
                .folder
                .plan_with(name, plan, attributes)
                .map_err(|error| refused_step(error, places)),
            Body::Scripted => Err(SchemaError::Scripted {
                migration: migration_name(),
            }),
            Body::PlannedRust if self.planned == Planned::Ignore => {
                self.warnings.push(Warning::PlannedIgnored {
                    migration: migration_name(),
                });

                Ok(())
            }
            Body::PlannedRust => Err(SchemaError::PlannedRust {
                migration: migration_name(),
            }),
            Body::Skipped => Ok(()),
        }
    }

    /// Refuses a native step of `plan` for another engine.
    fn check_natives(&self, name: &str, plan: &Plan) -> Result<(), SchemaError> {
        let other = plan
            .operations()
            .iter()
            .find_map(|operation| match operation {
                Operation::Native { engine, .. } if *engine != self.engine => Some(*engine),
                _ => None,
            });

        match other {
            Some(native) => Err(SchemaError::Native {
                migration: name.to_owned(),
                native,
                engine: self.engine,
            }),
            None => Ok(()),
        }
    }
}

/// The error of a step of a `schema_change!`, or of an attribute on one,
/// which is written at `places`.
fn refused_step(error: FoldError, places: &Places) -> SchemaError {
    let at = match error.attribute {
        Some(attribute) => places.attributes.get(attribute),
        None => error
            .step
            .and_then(|step| places.operations.get(step.checked_sub(1)?)),
    }
    .copied();

    match at {
        Some(at) => SchemaError::Step {
            at,
            source: boxed(error),
        },
        None => SchemaError::Script(boxed(error)),
    }
}

fn boxed(error: FoldError) -> Box<FoldError> {
    Box::new(error)
}
