//! The steps of types in catalogs: every part is checksummed, a composite's
//! step warns where it runs nothing, and an enum's is refused there.

use rupa_core::SqlType;
use rupa_core::custom::{CompositeField, CustomType, TypeName};
use rupa_core::schema::{ColumnType, TypeChange, TypeKind, TypeRef, ValuePosition};
use rupa_sql::SchemaError;

use super::plans::{assert_distinct_digests, planless};
use super::*;
use crate::Warning;

static STATUS: CustomType =
    CustomType::enumeration(&["new", "paid"]).named(TypeName::new(None, "status", r#""status""#));

static POINT: CustomType = CustomType::composite(
    TypeName::new(None, "point", r#""point""#),
    &[CompositeField::new("x", SqlType::I32, ColumnType::Int)],
);

const STATUS_REF: TypeRef = TypeRef::named("status");

const POINT_REF: TypeRef = TypeRef::named("point");

fn added(position: ValuePosition) -> Plan {
    Plan::new().alter_type(
        STATUS_REF,
        TypeChange::AddValue {
            value: "late",
            position,
        },
    )
}

fn point(change: TypeChange) -> Plan {
    Plan::new().alter_type(POINT_REF, change)
}

/// A catalog of `migrations`.
fn catalog_of(migrations: &[Planned<Reversible>]) -> Catalog<'_, Planned<Reversible>> {
    Catalog::new("primary", VersionScheme::Numbered, migrations).expect("valid catalog")
}

/// A planned migration with an up and a down plan.
struct Reversible(fn() -> Plan, fn() -> Plan);

impl MigrationInfo for Reversible {
    fn info(&self) -> &'static Metadata {
        planless()
    }
}

impl PlannedMigration for Reversible {
    fn plan(&self) -> Plan {
        (self.0)()
    }

    fn down(&self) -> Option<Plan> {
        Some((self.1)())
    }
}

#[test]
fn every_part_of_a_type_step_is_checksummed() {
    assert_distinct_digests(
        &[
            || Plan::new().create_type(&STATUS),
            || {
                Plan::new().create_type(
                    &CustomType::enumeration(&["new", "paid"]).named(TypeName::new(
                        Some("app"),
                        "status",
                        r#""app"."status""#,
                    )),
                )
            },
            || {
                Plan::new().create_type(
                    &CustomType::enumeration(&["paid", "new"]).named(TypeName::new(
                        None,
                        "status",
                        r#""status""#,
                    )),
                )
            },
            || Plan::new().create_type(&POINT),
            || added(ValuePosition::Last),
            || added(ValuePosition::Before("new")),
            || added(ValuePosition::After("new")),
            || added(ValuePosition::Before("paid")),
            || {
                Plan::new().alter_type(
                    STATUS_REF,
                    TypeChange::AddValue {
                        value: "early",
                        position: ValuePosition::Last,
                    },
                )
            },
            || {
                Plan::new().alter_type(
                    STATUS_REF.in_schema("app"),
                    TypeChange::AddValue {
                        value: "late",
                        position: ValuePosition::Last,
                    },
                )
            },
            || {
                Plan::new().alter_type(
                    STATUS_REF,
                    TypeChange::RenameValue {
                        from: "new",
                        to: "late",
                    },
                )
            },
            || {
                Plan::new().alter_type(
                    STATUS_REF,
                    TypeChange::RenameValue {
                        from: "paid",
                        to: "late",
                    },
                )
            },
            || {
                point(TypeChange::AddAttribute {
                    name: "y",
                    ty: ColumnType::Int,
                })
            },
            || {
                point(TypeChange::AddAttribute {
                    name: "y",
                    ty: ColumnType::BigInt,
                })
            },
            || {
                point(TypeChange::AlterAttribute {
                    name: "y",
                    ty: ColumnType::Int,
                })
            },
            || point(TypeChange::RenameAttribute { from: "x", to: "y" }),
            || point(TypeChange::DropAttribute { name: "y" }),
            || Plan::new().rename_type(POINT_REF, TypeKind::Composite, "place"),
            || Plan::new().rename_type(POINT_REF, TypeKind::Composite, "spot"),
            || Plan::new().rename_type(POINT_REF, TypeKind::Enum, "place"),
            || Plan::new().drop_type(POINT_REF, TypeKind::Composite),
            || Plan::new().drop_type(POINT_REF, TypeKind::Enum),
            || Plan::new().drop_type(STATUS_REF, TypeKind::Enum),
        ],
        "type steps must not share a checksum",
    );
}

/// Changing this value changes every applied checksum of a type step: it
/// needs a new `CHECKSUM_FORMAT`, never an updated expectation.
#[test]
fn type_step_encoding_is_stable() {
    let checksum = digest(Planned(Fixed(planless(), || {
        Plan::new()
            .create_type(&STATUS)
            .create_type(&POINT)
            .alter_type(
                STATUS_REF,
                TypeChange::AddValue {
                    value: "late",
                    position: ValuePosition::Before("paid"),
                },
            )
            .alter_type(
                POINT_REF,
                TypeChange::AddAttribute {
                    name: "y",
                    ty: ColumnType::Int,
                },
            )
            .rename_type(STATUS_REF, TypeKind::Enum, "state")
            .drop_type(POINT_REF, TypeKind::Composite)
    })));

    assert_eq!(
        checksum.expect("valid plan").to_string(),
        "c52ee25c2d5a06c564390683ad1f0f2dc184ec2994eaca4e110ac450ad6bb069"
    );
}

#[test]
fn a_composites_steps_warn_up_and_down_where_they_run_nothing() {
    let migrations = [Planned(Reversible(
        || {
            Plan::new().create_type(&POINT).alter_type(
                POINT_REF,
                TypeChange::AlterAttribute {
                    name: "x",
                    ty: ColumnType::BigInt,
                },
            )
        },
        || Plan::new().drop_type(POINT_REF, TypeKind::Composite),
    ))];
    let catalog = catalog_of(&migrations);
    let version = catalog.entries[0].version;
    let warning = |dialect| Warning::NoCompositeTypes {
        version,
        dialect,
        ty: POINT_REF,
    };

    assert_eq!(catalog.warnings(Engine::Postgres), []);
    assert_eq!(
        catalog.warnings(Engine::MySql),
        [DialectId::MySql; 3].map(warning)
    );
    assert_eq!(
        catalog.warnings(Engine::Sqlite),
        [DialectId::Sqlite; 3].map(warning)
    );
    assert_eq!(
        warning(DialectId::MySql).to_string(),
        "migration 1: mysql has no composite types, so the step on type `point` runs nothing"
    );

    for dialect in [DialectId::Postgres, DialectId::MySql, DialectId::Sqlite] {
        assert!(
            catalog
                .check(dialect, &[Policy::TransactionalRequired])
                .is_ok(),
            "{dialect:?}"
        );
    }
}

#[test]
fn an_enums_step_is_refused_where_there_are_no_enum_types() {
    let ups: [fn() -> Plan; 4] = [
        || Plan::new().create_type(&STATUS),
        || added(ValuePosition::Last),
        || added(ValuePosition::Before("new")),
        || added(ValuePosition::After("new")),
    ];

    for up in ups {
        let migrations = [Planned(Reversible(up, || {
            Plan::new().drop_type(STATUS_REF, TypeKind::Enum)
        }))];
        let catalog = catalog_of(&migrations);

        assert!(
            catalog
                .check(DialectId::Postgres, &[Policy::TransactionalRequired])
                .is_ok()
        );
        assert_eq!(catalog.warnings(Engine::MySql), []);

        for dialect in [DialectId::MySql, DialectId::Sqlite] {
            assert!(
                matches!(
                    catalog.check(dialect, &[Policy::TransactionalRequired]),
                    Err(ValidationError::Schema(ref error)) if matches!(
                        **error,
                        RenderError::Schema(ref schema) if **schema == SchemaError::EnumTypeStep {
                            ty: STATUS_REF,
                            dialect,
                        }
                    )
                ),
                "{up:?} on {dialect:?}"
            );
        }
    }
}
