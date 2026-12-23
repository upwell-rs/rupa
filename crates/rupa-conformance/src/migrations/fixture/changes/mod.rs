//! Sets of `schema_change!` migrations, which together take every step the
//! macro has. The schema generator's tests generate from the same files.

use rupa::DialectId;
use rupa::migrate::{Metadata, MigrationInfo, MigrationKind, Plan, PlannedMigration, Policy};

#[path = "steps/0002_change_shop.rs"]
mod change_shop;
#[path = "unique/0001_create_codes.rs"]
mod create_codes;
#[path = "composite/0001_create_homes.rs"]
mod create_homes;
#[path = "steps/0001_create_shop.rs"]
mod create_shop;
#[path = "steps/0003_ship.rs"]
mod ship;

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
