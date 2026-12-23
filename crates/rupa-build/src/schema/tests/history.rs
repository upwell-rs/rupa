//! A catalog of a few migrations, for the tests that generate from one.

use rupa::{EnumValue as _, VarChar};
use rupa_migrate::schema::{Table, TypeChange, TypeRef, ValuePosition};
use rupa_migrate::{
    Catalog, EntityAttributes, Metadata, MigrationInfo, MigrationKind, Plan, Policy, SchemaEffect,
    VersionScheme,
};

use super::*;

/// The change that puts `new` before the other labels.
const NEW_FIRST: TypeChange = TypeChange::AddValue {
    value: "new",
    position: ValuePosition::Before("open"),
};

/// The labels of `status` before a plan puts `new` in front of them.
#[derive(rupa::EnumValue, enumset::EnumSetType, Debug)]
#[enum_value(name = "status", rename_all = "lowercase")]
pub(super) enum Status {
    Open,
    Done,
}

/// A table of one value and a set of the enum.
#[derive(Debug, rupa::Entity)]
#[entity(table = "orders")]
struct Order {
    #[id(generated)]
    id: i64,
    status: Status,
    seen: enumset::EnumSet<Status>,
}

/// A second table, with an optional value of the enum.
#[derive(Debug, rupa::Entity)]
#[entity(table = "invoices")]
struct Invoice {
    #[id(generated)]
    id: i64,
    status: Option<Status>,
    note: VarChar<20>,
}

/// One migration of a test catalog: a plan, or without one, a script whose
/// code can't be read.
pub(super) struct Step {
    info: &'static Metadata,
    plan: Option<fn() -> Plan>,
    effect: SchemaEffect,
    attributes: &'static [EntityAttributes],
}

impl Step {
    /// The migration, which says `attributes` of the generated code.
    pub(super) fn saying(self, attributes: &'static [EntityAttributes]) -> Self {
        Self { attributes, ..self }
    }
}

impl MigrationInfo for Step {
    fn info(&self) -> &'static Metadata {
        self.info
    }

    fn planned(&self) -> Option<Plan> {
        self.plan.map(|plan| plan())
    }

    fn schema_effect(&self) -> SchemaEffect {
        self.effect
    }

    fn entity_attributes(&self) -> &'static [EntityAttributes] {
        self.attributes
    }
}

macro_rules! metadata {
    ($version:literal, $kind:ident) => {{
        const INFO: Metadata = Metadata {
            version: $version,
            description: "a test migration",
            policy: Policy::TransactionalRequired,
            kind: MigrationKind::$kind,
            inputs: &[],
        };

        &INFO
    }};
}

/// A planned migration of `version`.
pub(super) fn planned(info: &'static Metadata, plan: fn() -> Plan) -> Step {
    Step {
        info,
        plan: Some(plan),
        effect: SchemaEffect::Analyzed,
        attributes: &[],
    }
}

/// A scripted migration, whose header says `effect`.
pub(super) fn scripted(info: &'static Metadata, effect: SchemaEffect) -> Step {
    Step {
        info,
        plan: None,
        effect,
        attributes: &[],
    }
}

pub(super) fn first() -> &'static Metadata {
    metadata!("1", Incremental)
}

pub(super) fn second() -> &'static Metadata {
    metadata!("2", Incremental)
}

pub(super) fn third() -> &'static Metadata {
    metadata!("3", Incremental)
}

pub(super) fn second_snapshot() -> &'static Metadata {
    metadata!("2", Snapshot)
}

/// The enum, and a table of one value and a set of it.
pub(super) fn create() -> Plan {
    Plan::new()
        .create_type(Status::TYPE)
        .create_table(Table::of::<Order>())
}

/// A second table of the enum, and a label added before the others.
pub(super) fn extend() -> Plan {
    Plan::new()
        .create_table(Table::of::<Invoice>())
        .alter_type(TypeRef::named("status"), NEW_FIRST)
}

/// The label alone, added before the others.
pub(super) fn add_new() -> Plan {
    Plan::new().alter_type(TypeRef::named("status"), NEW_FIRST)
}

/// Who carries a [`Shipment`]: their bits are not their positions.
#[derive(rupa::EnumValue, enumset::EnumSetType, Debug)]
#[enum_value(name = "carrier", rename_all = "lowercase")]
enum Carrier {
    Post = 1,
    Courier = 0,
}

/// A table of a set of another enum.
#[derive(Debug, rupa::Entity)]
#[entity(table = "shipments")]
struct Shipment {
    #[id(generated)]
    id: i64,
    carried: enumset::EnumSet<Carrier>,
}

/// The enum and the table of another catalog.
pub(super) fn create_shipments() -> Plan {
    Plan::new()
        .create_type(Carrier::TYPE)
        .create_table(Table::of::<Shipment>())
}

/// [`create`], then [`extend`].
pub(super) fn enum_steps() -> [Step; 2] {
    [planned(first(), create), planned(second(), extend)]
}

/// `steps` as the `primary` catalog.
pub(super) fn catalog(steps: &[Step]) -> Catalog<'_, Step> {
    Catalog::new("primary", VersionScheme::Numbered, steps).expect("a valid catalog")
}

/// What `from_catalog` generates of `steps` for `engine`.
pub(super) fn from_catalog(steps: &[Step], options: SchemaOptions) -> Result<String, Error> {
    Migrations::from_catalog(&catalog(steps))
        .schema(options)
        .generate(&mut Vec::new())
}
