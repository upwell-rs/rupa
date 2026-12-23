//! A migration of any plan, and the comparison of one with another.

use rupa::DialectId;
use rupa::migrate::{
    Catalog, Checksum, Metadata, MigrationInfo, MigrationKind, Plan, PlannedMigration, Policy,
    Reversal, VersionScheme,
};

static METADATA: Metadata = Metadata {
    version: "1",
    description: "change",
    policy: Policy::NonTransactional,
    kind: MigrationKind::Incremental,
    inputs: &[],
};

/// Every dialect a checksum may differ by.
const DIALECTS: [DialectId; 3] = [DialectId::Postgres, DialectId::Sqlite, DialectId::MySql];

/// A migration of two plans.
pub struct Written {
    up: Plan,
    down: Option<Plan>,
}

impl MigrationInfo for Written {
    fn info(&self) -> &'static Metadata {
        &METADATA
    }

    fn planned(&self) -> Option<Plan> {
        Some(self.up.clone())
    }

    fn reversal(&self) -> Reversal {
        self.down
            .clone()
            .map_or(Reversal::Irreversible, Reversal::Planned)
    }
}

impl Written {
    pub fn new(up: Plan) -> Self {
        Self { up, down: None }
    }

    pub fn down(self, down: Plan) -> Self {
        Self {
            down: Some(down),
            ..self
        }
    }

    fn checksums(self) -> Vec<Checksum> {
        let entries = [self];
        let catalog =
            Catalog::new("primary", VersionScheme::Numbered, &entries).expect("a valid catalog");
        let entry = catalog.entries().next().expect("one migration");

        DIALECTS
            .into_iter()
            .map(|dialect| entry.checksum_for(dialect))
            .collect()
    }
}

/// Asserts that `change` does what `by_hand` does, and has its checksum.
#[track_caller]
pub fn assert_same(change: impl PlannedMigration, by_hand: Written) {
    let change = Written {
        up: change.plan(),
        down: change.down(),
    };

    assert_eq!(change.up, by_hand.up);
    assert_eq!(change.down, by_hand.down);
    assert_eq!(change.checksums(), by_hand.checksums());
}

/// Gives a migration of `schema_change!` the metadata `rupa-build` generates.
macro_rules! info {
    ($($migration:ty),+ $(,)?) => {
        $(impl rupa::migrate::MigrationInfo for $migration {
            fn info(&self) -> &'static rupa::migrate::Metadata {
                $crate::support::metadata()
            }
        })+
    };
}

pub(crate) use info;

/// The metadata of every migration here.
pub fn metadata() -> &'static Metadata {
    &METADATA
}
