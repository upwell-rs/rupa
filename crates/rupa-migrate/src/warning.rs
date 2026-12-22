//! [`Warning`]: what a run, a plan or a validation lets through but an
//! operator should know.

use std::fmt;

use rupa_core::dialect::DialectId;
use rupa_core::schema::{SchemaOp, TypeKind, TypeRef};

use crate::{Catalog, Engine, MigrationInfo, Operation, Plan, Version};

/// Something a migration does that works, but not as written everywhere.
/// [`ApplyReport`](crate::ApplyReport), [`ApplyPlan`](crate::ApplyPlan),
/// their revert counterparts and [`Catalog::warnings`](crate::Catalog::warnings)
/// list them.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
}

impl Warning {
    /// The migration the warning is about.
    pub fn version(&self) -> Version {
        match self {
            Self::NoCompositeTypes { version, .. } => *version,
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
        }
    }
}

impl<M: MigrationInfo> Catalog<'_, M> {
    /// What the catalog's planned migrations do on `engine` differently than
    /// written, up and down plans alike, in version order. Imperative bodies
    /// are left out: theirs are known only once they run.
    pub fn warnings(&self, engine: Engine) -> Vec<Warning> {
        let dialect = engine.dialect();

        self.entries
            .iter()
            .flat_map(|entry| {
                [entry.plan.as_ref(), entry.down()]
                    .into_iter()
                    .flat_map(move |plan| of_plan(entry.version, plan, dialect))
            })
            .collect()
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
