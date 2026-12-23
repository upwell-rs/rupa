//! Folding a migration history into a schema: from the newest snapshot that
//! can be read, then every later incremental.

use std::borrow::Cow;

use rupa_migrate::{
    DatabaseSchema, DeclaredEnum, Engine, FoldError, Folder, Operation, Plan, Version,
};

use super::{Planned, SchemaError};

/// One migration of a history, in version order.
#[derive(Debug)]
pub(crate) struct Migration<'a> {
    pub(crate) version: Version,
    pub(crate) snapshot: bool,
    /// How errors name it: its file, or its source.
    pub(crate) name: Cow<'a, str>,
    pub(crate) body: Body<'a>,
}

/// What can be read of a migration.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Body<'a> {
    /// A SQL file's script, which starts on `first_line` of it.
    Script { first_line: u32, sql: &'a str },
    /// The plan of a migration of a catalog.
    Plan(&'a Plan),
    /// A scripted migration's code.
    Scripted,
    /// A planned Rust migration of the crate that generates.
    PlannedRust,
    /// One its header says changes no table or type.
    Skipped,
}

impl Body<'_> {
    const fn is_readable(self) -> bool {
        matches!(self, Self::Script { .. } | Self::Plan(_))
    }
}

/// What a history leaves behind.
#[derive(Debug)]
pub(crate) struct Folded {
    pub(crate) schema: DatabaseSchema,
    pub(crate) enums: Vec<DeclaredEnum>,
    pub(crate) warnings: Vec<String>,
}

/// The schema of `engine` the `history` leaves behind, `planned` deciding
/// what a planned Rust migration does.
pub(crate) fn fold(
    engine: Engine,
    planned: Planned,
    history: &[Migration<'_>],
) -> Result<Folded, SchemaError> {
    let base = history
        .iter()
        .filter(|migration| migration.snapshot && migration.body.is_readable())
        .max_by_key(|migration| migration.version);
    let after = base.map(|base| base.version);
    let is_later = |migration: &&Migration<'_>| after.is_none_or(|after| migration.version > after);
    let mut reader = Reader {
        engine,
        planned,
        folder: Folder::new(engine),
        warnings: Vec::new(),
    };

    uncovered(history, is_later)?;

    for migration in base.into_iter().chain(
        history
            .iter()
            .filter(|migration| !migration.snapshot && is_later(migration)),
    ) {
        reader.read(migration)?;
    }

    let enums = reader.folder.declared_enums();

    Ok(Folded {
        schema: reader.folder.finish(),
        enums,
        warnings: reader.warnings,
    })
}

/// Refuses a snapshot later than the base, which therefore can't be read,
/// if none of the migrations it covers are left.
fn uncovered<'h, 'a: 'h>(
    history: &'h [Migration<'a>],
    is_later: impl Fn(&&'h Migration<'a>) -> bool,
) -> Result<(), SchemaError> {
    let gone = history
        .iter()
        .filter(|migration| migration.snapshot && !matches!(migration.body, Body::Skipped))
        .filter(&is_later)
        .find(|snapshot| {
            !history
                .iter()
                .any(|own| !own.snapshot && own.version <= snapshot.version)
        });

    match gone {
        Some(snapshot) => Err(SchemaError::Uncovered {
            snapshot: snapshot.name.to_string(),
        }),
        None => Ok(()),
    }
}

/// The folding of a history.
struct Reader {
    engine: Engine,
    planned: Planned,
    folder: Folder,
    warnings: Vec<String>,
}

impl Reader {
    fn read(&mut self, migration: &Migration<'_>) -> Result<(), SchemaError> {
        let name = migration.name.as_ref();
        let migration_name = || name.to_owned();

        match migration.body {
            Body::Script { first_line, sql } => self
                .folder
                .script(name, first_line, sql)
                .map_err(|error| SchemaError::Script(boxed(error))),
            Body::Plan(plan) => {
                self.check_natives(name, plan)?;
                self.folder
                    .plan(name, plan)
                    .map_err(|error| SchemaError::Catalog(boxed(error)))
            }
            Body::Scripted => Err(SchemaError::Scripted {
                migration: migration_name(),
            }),
            Body::PlannedRust if self.planned == Planned::Ignore => {
                self.warnings.push(format!(
                    "{name}: the planned migration is ignored, so what it changes is missing \
                     from the generated types"
                ));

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

fn boxed(error: FoldError) -> Box<FoldError> {
    Box::new(error)
}
