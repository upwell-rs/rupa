//! [`Warning`]: what a run, a plan or a validation lets through but an
//! operator should know.

use std::fmt;

use rupa_core::dialect::DialectId;
use rupa_core::schema::{SchemaOp, TypeKind, TypeRef};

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
}

impl Warning {
    /// The migration the warning is about.
    pub fn version(&self) -> Version {
        match self {
            Self::NoCompositeTypes { version, .. } | Self::UnknownName { version, .. } => *version,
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
        }
    }
}

impl<M: MigrationInfo> Catalog<'_, M> {
    /// What the catalog's planned migrations do on `engine` differently than
    /// written, up and down plans alike, and the names their steps use that
    /// no earlier migration creates, in version order. Imperative bodies
    /// are left out: theirs are known only once they run. So are the names
    /// used at or below the first snapshot, since the migrations that made
    /// them may have been removed once it replaced them.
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

/// The composite type `op` changes, if it runs nothing on `dialect`.
pub(crate) fn skipped(op: &SchemaOp, dialect: DialectId) -> Option<TypeRef> {
    match op.custom_type() {
        Some((ty, TypeKind::Composite)) if dialect != DialectId::Postgres => Some(ty),
        _ => None,
    }
}

/// The warnings of migration `version`'s `plan` on `dialect`, in step order.
pub(crate) fn of_plan(
    version: Version,
    plan: Option<&Plan>,
    dialect: DialectId,
) -> impl Iterator<Item = Warning> + '_ {
    plan.into_iter()
        .flat_map(Plan::operations)
        .filter_map(move |operation| match operation {
            Operation::Schema(op) => skipped(op, dialect).map(|ty| Warning::NoCompositeTypes {
                version,
                dialect,
                ty,
            }),
            _ => None,
        })
}
