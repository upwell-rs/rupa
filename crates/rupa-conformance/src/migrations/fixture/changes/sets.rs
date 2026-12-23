//! Which migrations make each set, and which sets each engine runs.

use rupa::DialectId;
use rupa::migrate::{Metadata, MigrationInfo, MigrationKind, Plan, PlannedMigration, Policy};

use super::{change_shop, create_codes, create_homes, create_shop, ship};

/// A migration of a set.
pub type Change = &'static (dyn PlannedMigration + Send + Sync);

/// What a generated catalog would say of each migration. A run has its own,
/// in [`Written`].
const UNUSED: Metadata = Metadata {
    version: "1",
    description: "a change",
    policy: Policy::TransactionalRequired,
    kind: MigrationKind::Incremental,
    inputs: &[],
};

macro_rules! info {
    ($($migration:ty),+) => {
        $(impl MigrationInfo for $migration {
            fn info(&self) -> &'static Metadata {
                &UNUSED
            }
        })+
    };
}

info!(
    create_shop::CreateShop,
    change_shop::ChangeShop,
    ship::Ship,
    create_codes::CreateCodes,
    create_homes::CreateHomes
);

/// Every step each engine takes, its last migration in parts and with a
/// `down`.
const STEPS: &[Change] = &[
    &create_shop::CreateShop,
    &change_shop::ChangeShop,
    &ship::Ship,
];

/// What SQLite can't add to a table.
const UNIQUE: &[Change] = &[&create_codes::CreateCodes];

/// What only PostgreSQL has.
const COMPOSITE: &[Change] = &[&create_homes::CreateHomes];

/// The sets `dialect` runs, each on a database of its own.
pub fn changes(dialect: DialectId) -> &'static [&'static [Change]] {
    match dialect {
        DialectId::Postgres => &[STEPS, UNIQUE, COMPOSITE],
        DialectId::MySql => &[STEPS, UNIQUE],
        _ => &[STEPS],
    }
}

/// One migration of a set, under metadata the run chooses; wrap it in
/// `Planned`.
pub struct Written(pub &'static Metadata, pub Change);

impl MigrationInfo for Written {
    fn info(&self) -> &'static Metadata {
        self.0
    }
}

impl PlannedMigration for Written {
    fn plan(&self) -> Plan {
        self.1.plan()
    }

    fn down(&self) -> Option<Plan> {
        self.1.down()
    }
}
