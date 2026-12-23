//! The sets of `schema_change!` migrations under the policy an engine takes:
//! their files can't name one, since MySQL takes only nontransactional
//! migrations and SQLite only transactional ones.

use rupa::DialectId;
use rupa::migrate::{EntityAttributes, Metadata, MigrationInfo, Plan, Planned};
use rupa::migrate::{PlannedMigration, Policy, Reversal};

use crate::{composite, steps, unique};

/// Each set, and the engines that run it.
pub const SETS: &[(&str, &[DialectId])] = &[
    (
        "steps",
        &[DialectId::Postgres, DialectId::MySql, DialectId::Sqlite],
    ),
    ("unique", &[DialectId::Postgres, DialectId::MySql]),
    ("composite", &[DialectId::Postgres]),
];

/// A migration of a set, under other metadata.
pub struct Under(&'static Metadata, &'static (dyn MigrationInfo + Sync));

impl MigrationInfo for Under {
    fn info(&self) -> &'static Metadata {
        self.0
    }

    fn entity_attributes(&self) -> &'static [EntityAttributes] {
        self.1.entity_attributes()
    }
}

impl PlannedMigration for Under {
    fn plan(&self) -> Plan {
        self.1.planned().expect("a planned migration")
    }

    fn down(&self) -> Option<Plan> {
        match self.1.reversal() {
            Reversal::Planned(plan) => Some(plan),
            _ => None,
        }
    }
}

/// The migrations of `set` as `dialect` runs them.
///
/// Panics if `set` is none of [`SETS`].
pub fn under(dialect: DialectId, set: &str) -> Vec<Planned<Under>> {
    match set {
        "steps" => entries(dialect, steps::ENTRIES),
        "unique" => entries(dialect, unique::ENTRIES),
        "composite" => entries(dialect, composite::ENTRIES),
        other => panic!("no set `{other}`"),
    }
}

fn entries<M>(dialect: DialectId, set: &'static [M]) -> Vec<Planned<Under>>
where
    M: MigrationInfo + Sync,
{
    set.iter()
        .map(|migration| {
            let policy = match dialect {
                DialectId::MySql => Policy::NonTransactional,
                _ => Policy::TransactionalRequired,
            };
            let metadata = Box::leak(Box::new(Metadata {
                policy,
                ..*migration.info()
            }));

            Planned(Under(metadata, migration))
        })
        .collect()
}
