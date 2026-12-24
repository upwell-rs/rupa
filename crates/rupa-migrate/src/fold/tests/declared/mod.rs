//! The enums plans declare: which columns are theirs, and which bit a set
//! keeps for each label, whether the plans are folded or a catalog's are
//! followed.

use rupa_core::custom::{CustomType, TypeName};
use rupa_core::schema::{TypeChange, TypeKind, TypeRef, ValuePosition};

use super::checked::{catalog, snapshot, up};
use super::*;
use crate::fixtures::Fixture;
use crate::{BitDoubt, CoveredBody, DeclaredEnum, DeclaredForm, Planned};

mod ahead;
mod bits;
mod columns;
mod renamed;
mod replaced;
mod unsure;

/// Labels alone, which say nothing of their bits.
static CREATED: CustomType = status(&["open", "done"]);

/// The same after [`add_new`].
static LATER: CustomType = status(&["new", "open", "done"]);

/// The enum of an application that gave its variants discriminants.
static SAID: CustomType = LATER.with_bits(&[2, 0, 1]);

/// One that added a variant before the others without them.
static MOVED: CustomType = LATER.with_bits(&[0, 1, 2]);

/// [`LATER`] by another name.
static OTHER: CustomType = other(&["new", "open", "done"]);

static CREATED_BY_APP: CustomType = CREATED.with_bits(&[0, 1]);

/// The enum in `public`, PostgreSQL's own schema.
static IN_PUBLIC: CustomType = CustomType::enumeration(&["open", "done"]).named(TypeName::new(
    Some("public"),
    "status",
    r#""public"."status""#,
));

static CREATED_SET: CustomType = CustomType::set(&CREATED);

static LATER_SET: CustomType = CustomType::set(&LATER);

static OTHER_SET: CustomType = CustomType::set(&OTHER);

static SAID_SET: CustomType = CustomType::set(&SAID);

static MOVED_SET: CustomType = CustomType::set(&MOVED);

/// [`LATER`] with a label no step has added.
static LISTED: CustomType = status(&["late", "new", "open", "done"]);

static LISTED_SET: CustomType = CustomType::set(&LISTED);

static CREATED_BY_APP_SET: CustomType = CustomType::set(&CREATED_BY_APP);

static PUBLIC_SET: CustomType = CustomType::set(&IN_PUBLIC);

/// The labels of [`SAID`] with their bits.
const SAID_BITS: &str = "new=2 open=0 done=1";

const STATUS: TypeRef = TypeRef::named("status");

const OTHER_REF: TypeRef = TypeRef::named("other");

const fn status(labels: &'static [&'static str]) -> CustomType {
    CustomType::enumeration(labels).named(TypeName::new(None, "status", r#""status""#))
}

const fn other(labels: &'static [&'static str]) -> CustomType {
    CustomType::enumeration(labels).named(TypeName::new(None, "other", r#""other""#))
}

/// `name (status, seen)`: a value of `ty` and a set of `set`.
fn typed(name: &'static str, ty: &'static CustomType, set: &'static CustomType) -> Table {
    Table::named(name)
        .column(ColumnDef::new("status", ColumnType::Custom(ty)))
        .column(seen(set))
}

fn create() -> Plan {
    Plan::new()
        .create_type(&CREATED)
        .create_table(typed("orders", &CREATED, &CREATED_SET))
}

/// Adds `new` before the labels there are.
fn add_new() -> Plan {
    Plan::new().alter_type(
        STATUS,
        TypeChange::AddValue {
            value: "new",
            position: ValuePosition::Before("open"),
        },
    )
}

/// Renames `open` to `started`.
fn start() -> Plan {
    Plan::new().alter_type(
        STATUS,
        TypeChange::RenameValue {
            from: "open",
            to: "started",
        },
    )
}

/// A snapshot of [`create`] and [`add_new`].
fn squashed() -> Plan {
    Plan::new()
        .create_type(&LATER)
        .create_table(typed("orders", &LATER, &LATER_SET))
}

fn seen(set: &'static CustomType) -> ColumnDef {
    ColumnDef::new("seen", ColumnType::Custom(set))
}

/// A set of the enum alone, which PostgreSQL keeps when the type is dropped.
fn watched(set: &'static CustomType) -> Table {
    Table::named("orders").column(seen(set))
}

/// A set of [`CREATED`], and no type.
fn watch_created() -> Plan {
    Plan::new().create_table(watched(&CREATED_SET))
}

/// A set of [`CREATED_BY_APP`], and no type.
fn watch_created_by_app() -> Plan {
    Plan::new().create_table(watched(&CREATED_BY_APP_SET))
}

/// `invoices`, of the enum with the bits [`SAID`] has, and no type.
fn invoice_said() -> Plan {
    Plan::new().create_table(typed("invoices", &SAID, &SAID_SET))
}

/// Drops `orders` and makes it again as a set of `set`.
fn again(set: &'static CustomType) -> Plan {
    Plan::new()
        .drop_table(TableRef::new("orders"))
        .create_table(watched(set))
}

/// A set of the enum with the bits [`SAID`] has, and no type.
fn watch_said() -> Plan {
    Plan::new().create_table(watched(&SAID_SET))
}

/// The enum as labels alone.
fn make() -> Plan {
    Plan::new().create_type(&LATER)
}

fn drop_status() -> Plan {
    Plan::new().drop_type(STATUS, TypeKind::Enum)
}

/// SQL that may have changed anything.
fn unread() -> Plan {
    Plan::new().sql(OPAQUE)
}

fn contradicted(label: &str) -> Option<BitDoubt> {
    Some(BitDoubt::Contradicted(label.to_owned()))
}

fn untold(label: &str) -> Option<BitDoubt> {
    Some(BitDoubt::Untold(label.to_owned()))
}

/// The labels of `declared` with their bits, and why they aren't certain.
fn bits(declared: &DeclaredEnum) -> (String, Option<BitDoubt>) {
    let labels: Vec<String> = declared
        .labels
        .iter()
        .map(|label| format!("{}={}", label.name, label.bit))
        .collect();

    (labels.join(" "), declared.doubt.clone())
}

/// The bits of the one enum of `enums`, which `engine` has.
fn only(engine: Engine, enums: &[DeclaredEnum]) -> (String, Option<BitDoubt>) {
    assert_eq!(enums.len(), 1, "{engine:?}: {enums:?}");

    bits(&enums[0])
}

/// The enums `plans` declare on `engine`, starting from `squashed`, if given,
/// which stands for all of them. Folding them and following a catalog of them
/// has to give the same.
fn declared(
    engine: Engine,
    plans: &[fn() -> Plan],
    squashed: Option<fn() -> Plan>,
) -> Vec<DeclaredEnum> {
    let versions = ["1", "2", "3", "4"];
    let last = versions[plans.len() - 1];
    let migrations: Vec<Planned<Fixture>> = versions
        .into_iter()
        .zip(plans)
        .map(|(version, plan)| up(version, *plan, None))
        .chain(squashed.map(|plan| snapshot(last, plan)))
        .collect();
    let followed = Folder::followed(engine, &catalog(&migrations)).enums;
    let built: Vec<Plan> = plans.iter().map(|plan| plan()).collect();
    let mut folder = Folder::new(engine);

    match squashed.map(|plan| plan()) {
        Some(plan) => {
            folder.plan(last, &plan).expect("the snapshot folds");
            folder.cover(
                Some(&plan),
                versions
                    .into_iter()
                    .zip(built.iter().map(|plan| CoveredBody::Plan(plan, &[]))),
            );
        }
        None => built
            .iter()
            .for_each(|plan| folder.plan("a plan", plan).expect("the plans fold")),
    }

    assert_eq!(folder.declared_enums(), followed, "{engine:?}");

    followed
}

/// Why the bits of the one enum `plans` declare on `engine` aren't certain.
fn declared_doubt(engine: Engine, plans: &[fn() -> Plan]) -> Option<BitDoubt> {
    only(engine, &declared(engine, plans, None)).1
}

/// The bits of the one enum `plans` declare, which are the same on every
/// engine.
fn declared_bits(
    plans: &[fn() -> Plan],
    squashed: Option<fn() -> Plan>,
) -> (String, Option<BitDoubt>) {
    let mut each = Engine::ALL
        .into_iter()
        .map(|engine| only(engine, &declared(engine, plans, squashed)));
    let first = each.next().expect("an engine");

    assert!(each.all(|other| other == first));

    first
}

/// The bits of the one enum a catalog of `migrations` declares on `engine`.
fn followed_bits(engine: Engine, migrations: &[Planned<Fixture>]) -> (String, Option<BitDoubt>) {
    only(
        engine,
        &Folder::followed(engine, &catalog(migrations)).enums,
    )
}

/// The bits of the one enum `plans` declare on PostgreSQL.
fn on_postgres(
    plans: &[fn() -> Plan],
    squashed: Option<fn() -> Plan>,
) -> (String, Option<BitDoubt>) {
    only(
        Engine::Postgres,
        &declared(Engine::Postgres, plans, squashed),
    )
}
