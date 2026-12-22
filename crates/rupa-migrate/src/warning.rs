//! [`Warning`]: what a run, a plan or a validation lets through but an
//! operator should know.

use std::fmt;

use rupa_core::dialect::DialectId;
use rupa_core::schema::{SchemaOp, TypeKind, TypeRef};

use crate::fold::Unknown;
use crate::{Catalog, Engine, MigrationInfo, Operation, Plan, SchemaObject, Version};

/// Something a migration does that works, but not as written everywhere.
/// [`ApplyReport`](crate::ApplyReport), [`ApplyPlan`](crate::ApplyPlan),
/// their revert counterparts and [`Catalog::warnings`](crate::Catalog::warnings)
/// list them.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Warning {
    /// A step of a composite type runs nothing, since the dialect has no
    /// composite types. A column of the type is refused there, so only the
    /// type itself is missing.
    #[non_exhaustive]
    NoCompositeTypes {
        /// The migration with the step.
        version: Version,
        /// The dialect without composite types.
        dialect: DialectId,
        /// The composite type.
        ty: TypeRef,
    },
    /// A step uses a name that no earlier migration creates. The database
    /// may hold it all the same, so the step is sent as written.
    #[non_exhaustive]
    UnknownName {
        /// The migration with the step.
        version: Version,
        /// What the step uses.
        object: SchemaObject,
    },
    /// A step on an enum may leave a column of it as it is, since the
    /// dialect has no enum types and no step rupa can read tells of the
    /// column: a SQL step or an imperative migration may have made it, or it
    /// names the enum another way. A SQL step can change such a column.
    #[non_exhaustive]
    UnknownEnumColumns {
        /// The migration with the step.
        version: Version,
        /// The dialect without enum types.
        dialect: DialectId,
        /// The enum.
        ty: TypeRef,
    },
}

impl Warning {
    /// The migration the warning is about.
    pub fn version(&self) -> Version {
        match self {
            Self::NoCompositeTypes { version, .. }
            | Self::UnknownName { version, .. }
            | Self::UnknownEnumColumns { version, .. } => *version,
        }
    }

    /// The warning of `unknown`, which a step of migration `version` uses on
    /// `dialect`.
    pub(crate) fn unknown(version: Version, dialect: DialectId, unknown: Unknown) -> Self {
        match unknown {
            Unknown::Name(object) => Self::UnknownName { version, object },
            Unknown::Columns(ty) => Self::UnknownEnumColumns {
                version,
                dialect,
                ty,
            },
        }
    }
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoCompositeTypes {
                version,
                dialect,
                ty,
            } => write!(
                f,
                "migration {version}: {} has no composite types, so the step on type `{ty}` runs nothing",
                dialect.as_str()
            ),
            Self::UnknownName { version, object } => {
                write!(
                    f,
                    "migration {version}: no earlier migration creates {object}"
                )
            }
            Self::UnknownEnumColumns {
                version,
                dialect,
                ty,
            } => write!(
                f,
                "migration {version}: {} has no enum types, and the migrations before the step on enum `{ty}` don't show every column of it, so it may leave one unchanged",
                dialect.as_str()
            ),
        }
    }
}

impl<M: MigrationInfo> Catalog<'_, M> {
    /// What the catalog's planned migrations do on `engine` differently than
    /// written, up and down plans alike, the names their steps use that no
    /// earlier migration creates, and the enums whose columns a step may
    /// miss, in version order. Imperative bodies are left out: theirs are
    /// known only once they run. So are the names used at or below the first
    /// snapshot, since the migrations that made them may have been removed
    /// once it replaced them.
    ///
    /// A step that can't follow the migrations before it is
    /// [`validate`](Catalog::validate)'s error, not a warning; the names
    /// before it are listed all the same.
    pub fn warnings(&self, engine: Engine) -> Vec<Warning> {
        let dialect = engine.dialect();
        let mut warnings: Vec<_> = self
            .entries
            .iter()
            .flat_map(|entry| {
                [entry.plan.as_ref(), entry.down()]
                    .into_iter()
                    .flat_map(move |plan| of_plan(entry.version, plan, dialect))
            })
            .collect();

        let _ = self.fold(engine, &mut warnings);

        warnings.sort_by_key(Warning::version);

        warnings
    }
}

/// The warning of the step `op` of migration `version`, if it is on a
/// composite type and runs nothing on `dialect`.
pub(crate) fn skipped(version: Version, op: &SchemaOp, dialect: DialectId) -> Option<Warning> {
    match op.custom_type() {
        Some((ty, TypeKind::Composite)) if dialect != DialectId::Postgres => {
            Some(Warning::NoCompositeTypes {
                version,
                dialect,
                ty,
            })
        }
        _ => None,
    }
}

/// The steps of migration `version`'s `plan` that run nothing on `dialect`,
/// in step order.
fn of_plan(
    version: Version,
    plan: Option<&Plan>,
    dialect: DialectId,
) -> impl Iterator<Item = Warning> + '_ {
    plan.into_iter()
        .flat_map(Plan::operations)
        .filter_map(move |operation| match operation {
            Operation::Schema(op) => skipped(version, op, dialect),
            _ => None,
        })
}
