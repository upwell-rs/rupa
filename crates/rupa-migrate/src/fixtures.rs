//! A planned migration the tests of several modules build.

use crate::{
    EntityAttributes, Metadata, MigrationInfo, MigrationKind, Plan, Planned, PlannedMigration,
    Policy,
};

/// A planned migration whose plans come from functions.
pub(crate) struct Fixture {
    metadata: &'static Metadata,
    up: fn() -> Plan,
    down: Option<fn() -> Plan>,
    attributes: &'static [EntityAttributes],
}

impl Fixture {
    /// A migration running `up`, without a down plan.
    pub(crate) const fn new(metadata: &'static Metadata, up: fn() -> Plan) -> Self {
        Self {
            metadata,
            up,
            down: None,
            attributes: &[],
        }
    }

    /// The same migration, which says `attributes` of the generated code.
    pub(crate) const fn attributes(self, attributes: &'static [EntityAttributes]) -> Self {
        Self { attributes, ..self }
    }

    /// The same migration, undone by `down`.
    pub(crate) const fn down(self, down: fn() -> Plan) -> Self {
        Self {
            down: Some(down),
            ..self
        }
    }

    /// It as a catalog's member.
    pub(crate) const fn planned(self) -> Planned<Self> {
        Planned(self)
    }
}

impl MigrationInfo for Fixture {
    fn info(&self) -> &'static Metadata {
        self.metadata
    }

    fn entity_attributes(&self) -> &'static [EntityAttributes] {
        self.attributes
    }
}

impl PlannedMigration for Fixture {
    fn plan(&self) -> Plan {
        (self.up)()
    }

    fn down(&self) -> Option<Plan> {
        self.down.map(|down| down())
    }
}

/// The metadata of `version`, a transactional migration without inputs.
pub(crate) fn metadata(version: &'static str, kind: MigrationKind) -> &'static Metadata {
    Box::leak(Box::new(Metadata {
        version,
        description: "fixture",
        policy: Policy::TransactionalRequired,
        kind,
        inputs: &[],
    }))
}
