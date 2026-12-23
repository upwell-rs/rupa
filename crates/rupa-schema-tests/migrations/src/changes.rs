//! The sets of `schema_change!` migrations under the policy an engine takes:
//! their files can't name one, since MySQL takes only nontransactional
//! migrations and SQLite only transactional ones.

use rupa::DialectId;
use rupa::migrate::{EntityAttributes, Metadata, MigrationInfo, Plan, Planned};
use rupa::migrate::{PlannedMigration, Policy, Reversal};

use crate::{composite, steps, unique};

/// A set of `schema_change!` migrations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Set {
    /// Every step each engine takes.
    Steps,
    /// What SQLite can't add to a table.
    Unique,
    /// What only PostgreSQL has.
    Composite,
}

impl Set {
    /// Every set.
    pub const ALL: [Self; 3] = [Self::Steps, Self::Unique, Self::Composite];

    /// The set of the [`name`](Self::name) `name`.
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|set| set.name() == name)
    }

    /// Its stream's name, which is its directory's too.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Steps => "steps",
            Self::Unique => "unique",
            Self::Composite => "composite",
        }
    }

    /// The engines that run it.
    pub const fn dialects(self) -> &'static [DialectId] {
        match self {
            Self::Steps => &[DialectId::Postgres, DialectId::MySql, DialectId::Sqlite],
            Self::Unique => &[DialectId::Postgres, DialectId::MySql],
            Self::Composite => &[DialectId::Postgres],
        }
    }
}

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
pub fn under(dialect: DialectId, set: Set) -> Vec<Planned<Under>> {
    match set {
        Set::Steps => entries(dialect, steps::ENTRIES),
        Set::Unique => entries(dialect, unique::ENTRIES),
        Set::Composite => entries(dialect, composite::ENTRIES),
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
