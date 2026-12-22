//! Steps on enum and composite types, which PostgreSQL alone reports.

use rupa_core::SqlType;
use rupa_core::custom::{CompositeField, CustomType, TypeName};
use rupa_core::schema::{ColumnDef, ColumnType, TypeChange, TypeKind, TypeRef, ValuePosition};

use super::*;
use crate::{DatabaseColumnType, DatabaseType, DatabaseTypeKind};

static STATUS: CustomType =
    CustomType::enumeration(&["new", "paid"]).named(TypeName::new(None, "status", r#""status""#));

static POINT: CustomType = CustomType::composite(
    TypeName::new(None, "point", r#""point""#),
    &[CompositeField::new("x", SqlType::I32, ColumnType::Int)],
);

const STATUS_REF: TypeRef = TypeRef::named("status");

const POINT_REF: TypeRef = TypeRef::named("point");

/// Both types, and `orders (status)` of the enum.
fn typed() -> Plan {
    Plan::new()
        .create_type(&STATUS)
        .create_type(&POINT)
        .create_table(
            Table::named("orders").column(ColumnDef::new("status", ColumnType::Custom(&STATUS))),
        )
}

/// The type `name` of `schema`.
fn ty<'s>(schema: &'s DatabaseSchema, name: &str) -> &'s DatabaseType {
    schema
        .types
        .iter()
        .find(|ty| ty.name == name)
        .unwrap_or_else(|| panic!("type {name} in {schema:?}"))
}

/// The labels of the enum `name`.
fn labels(schema: &DatabaseSchema, name: &str) -> Vec<String> {
    match &ty(schema, name).kind {
        DatabaseTypeKind::Enum(labels) => labels.clone(),
        other => panic!("{name} is an enum: {other:?}"),
    }
}

/// The fields of the composite `name`, with how each is declared.
fn fields(schema: &DatabaseSchema, name: &str) -> Vec<(String, String)> {
    match &ty(schema, name).kind {
        DatabaseTypeKind::Composite(fields) => fields
            .iter()
            .map(|field| (field.name.clone(), field.declared.clone()))
            .collect(),
        other => panic!("{name} is a composite: {other:?}"),
    }
}

#[test]
fn enum_labels_are_added_where_asked_and_renamed() {
    let add = |value, position| TypeChange::AddValue { value, position };
    let schema = fold(
        Engine::Postgres,
        &[
            typed(),
            Plan::new()
                .alter_type(STATUS_REF, add("late", ValuePosition::Last))
                .alter_type(STATUS_REF, add("draft", ValuePosition::Before("new")))
                .alter_type(STATUS_REF, add("open", ValuePosition::After("new")))
                .alter_type(
                    STATUS_REF,
                    TypeChange::RenameValue {
                        from: "paid",
                        to: "settled",
                    },
                ),
        ],
    );

    assert_eq!(
        labels(&schema, "status"),
        ["draft", "new", "open", "settled", "late"]
    );
}

#[test]
fn composite_fields_are_added_renamed_retyped_and_dropped() {
    let schema = fold(
        Engine::Postgres,
        &[
            typed(),
            Plan::new()
                .alter_type(
                    POINT_REF,
                    TypeChange::AddAttribute {
                        name: "y",
                        ty: ColumnType::Int,
                    },
                )
                .alter_type(
                    POINT_REF,
                    TypeChange::AddAttribute {
                        name: "z",
                        ty: ColumnType::Int,
                    },
                )
                .alter_type(
                    POINT_REF,
                    TypeChange::RenameAttribute {
                        from: "x",
                        to: "east",
                    },
                )
                .alter_type(
                    POINT_REF,
                    TypeChange::AlterAttribute {
                        name: "y",
                        ty: ColumnType::BigInt,
                    },
                )
                .alter_type(POINT_REF, TypeChange::DropAttribute { name: "z" }),
        ],
    );

    assert_eq!(
        fields(&schema, "point"),
        [
            ("east".to_owned(), "integer".to_owned()),
            ("y".to_owned(), "bigint".to_owned())
        ]
    );
}

#[test]
fn renaming_a_type_renames_it_for_its_columns() {
    let schema = fold(
        Engine::Postgres,
        &[
            typed(),
            Plan::new().rename_type(STATUS_REF, TypeKind::Enum, "state"),
        ],
    );
    let column = &table(&schema, "orders").columns[0];

    assert_eq!(column.declared, "state");
    assert_eq!(
        column.ty,
        DatabaseColumnType::Named {
            schema: None,
            name: "state".to_owned()
        }
    );
    assert_eq!(labels(&schema, "state"), ["new", "paid"]);
}

#[test]
fn a_type_drops_only_once_no_column_uses_it() {
    let used = refusal(
        Engine::Postgres,
        &[typed(), Plan::new().drop_type(STATUS_REF, TypeKind::Enum)],
    );
    let schema = fold(
        Engine::Postgres,
        &[
            typed(),
            Plan::new().drop_type(POINT_REF, TypeKind::Composite),
        ],
    );
    let names: Vec<_> = schema.types.iter().map(|ty| ty.name.as_str()).collect();

    assert_eq!(
        used.to_string(),
        "2, step 1: type `status` is still used by column `status` of table `orders`"
    );
    assert_eq!(names, ["status"]);
}

#[test]
fn a_label_or_field_no_step_made_is_refused() {
    let cases = [
        (
            STATUS_REF,
            TypeChange::RenameValue {
                from: "lost",
                to: "found",
            },
            "label `lost` of type `status`",
        ),
        (
            POINT_REF,
            TypeChange::DropAttribute { name: "w" },
            "field `w` of type `point`",
        ),
    ];

    for (ty, change, object) in cases {
        let error = refusal(
            Engine::Postgres,
            &[typed(), Plan::new().alter_type(ty, change)],
        );

        assert_eq!(
            error.kind.to_string(),
            format!("no earlier migration creates {object}")
        );
    }
}

#[test]
fn type_steps_change_nothing_outside_postgres() {
    let dropped = || Plan::new().drop_type(STATUS_REF, TypeKind::Enum);

    for engine in [Engine::MySql, Engine::Sqlite] {
        for plans in [vec![typed()], vec![typed(), dropped()]] {
            let schema = fold(engine, &plans);

            assert_eq!(schema.types, [], "{engine:?}");
            assert_eq!(columns(&schema, "orders"), ["status"], "{engine:?}");
        }
    }
}
