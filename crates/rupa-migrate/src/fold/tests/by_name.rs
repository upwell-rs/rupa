//! Columns of a type a step only names, and keys over columns it only names.

use std::error::Error;

use rupa_core::SqlType;
use rupa_core::custom::{CompositeField, CustomType, TypeName};
use rupa_core::schema::{
    ColumnDef, ColumnType, IndexColumn, TypeChange, TypeKind, TypeRef, Unique, ValuePosition,
};

use super::*;
use crate::{DatabaseColumn, DatabaseColumnType, SchemaObject};

const STATUS: TypeName = TypeName::new(None, "Order Status", r#""Order Status""#);

static ENUM: CustomType = CustomType::enumeration(&["new", "paid"]).named(STATUS);

static ENUM_NAMED: CustomType = CustomType::by_name(STATUS);

static SET: CustomType = CustomType::set(&ENUM);

static SET_NAMED: CustomType = CustomType::set(&ENUM_NAMED);

const POINT: TypeName = TypeName::new(None, "point", r#""point""#);

static COMPOSITE: CustomType = CustomType::composite(
    POINT,
    &[CompositeField::new("x", SqlType::I32, ColumnType::Int)],
);

static COMPOSITE_NAMED: CustomType = CustomType::by_name(POINT);

/// Adds the column `field` of `ty` to `authors`.
fn add(ty: &'static CustomType) -> Plan {
    Plan::new().add_column_to(
        AUTHORS,
        ColumnDef::new("field", ColumnType::Custom(ty)).nullable(),
    )
}

/// `authors` and the types.
fn created() -> Plan {
    Plan::new()
        .create_type(&ENUM)
        .create_type(&COMPOSITE)
        .create_table(authors())
}

/// The column `field` that the last of `plans` leaves.
fn field(engine: Engine, plans: &[Plan]) -> DatabaseColumn {
    table(&fold(engine, plans), "authors")
        .columns
        .last()
        .expect("a column")
        .clone()
}

/// What `error` comes down to.
fn cause(error: &FoldError) -> String {
    let mut cause: &dyn Error = error;

    while let Some(source) = cause.source() {
        cause = source;
    }

    cause.to_string()
}

#[test]
fn a_named_enum_is_the_enum_an_earlier_plan_created() {
    let late = Plan::new().alter_type(
        TypeRef::from(STATUS),
        TypeChange::AddValue {
            value: "late",
            position: ValuePosition::Last,
        },
    );

    for engine in Engine::ALL {
        for (typed, named) in [(&ENUM, &ENUM_NAMED), (&SET, &SET_NAMED)] {
            for plans in [
                [created(), add(named), Plan::new().sql("SELECT 1")],
                [created(), late.clone(), add(named)],
                [created(), add(named), late.clone()],
            ] {
                let expected = plans.clone().map(|plan| match plan == add(named) {
                    true => add(typed),
                    false => plan,
                });

                assert_eq!(
                    field(engine, &plans),
                    field(engine, &expected),
                    "{engine:?}"
                );
            }
        }
    }
}

#[test]
fn a_named_composite_is_the_one_an_earlier_plan_created() {
    let engine = Engine::Postgres;

    assert_eq!(
        field(engine, &[created(), add(&COMPOSITE_NAMED)]),
        field(engine, &[created(), add(&COMPOSITE)])
    );
}

#[test]
fn a_name_no_plan_created_is_a_type_of_the_database() {
    static CITEXT: CustomType = CustomType::by_name(TypeName::new(None, "citext", r#""citext""#));
    static CODE: CustomType =
        CustomType::by_name(TypeName::new(None, "VARCHAR(20)", r#""VARCHAR(20)""#));
    let code = DatabaseColumnType::Known(ColumnType::VarChar(20));

    for engine in Engine::ALL {
        let citext = field(engine, &[created(), add(&CITEXT)]);

        assert_eq!(citext.declared, "citext");
        assert_eq!(citext.ty, DatabaseColumnType::Unknown);
        assert_eq!(field(engine, &[created(), add(&CODE)]).ty, code);
    }
}

#[test]
fn a_named_type_that_was_dropped_is_refused() {
    let dropped = Plan::new().drop_type(TypeRef::from(STATUS), TypeKind::Enum);

    for engine in Engine::ALL {
        for ty in [&ENUM_NAMED, &SET_NAMED] {
            let error = refusal(engine, &[created(), dropped.clone(), add(ty)]);

            assert!(
                matches!(
                    &*error.kind,
                    FoldErrorKind::Dropped { object: SchemaObject::Type { name, .. }, by }
                        if name == "Order Status" && by == "2"
                ),
                "{engine:?}: {error}"
            );
        }
    }
}

#[test]
fn mysql_needs_the_labels_of_a_named_set() {
    let error = refusal(Engine::MySql, &[both(), add(&SET_NAMED)]);

    assert_eq!(
        cause(&error),
        "MySql lists the labels of column `field`, but no earlier migration creates the enum \
         `Order Status`"
    );
    assert_eq!(
        field(Engine::Sqlite, &[both(), add(&SET_NAMED)]).declared,
        "INTEGER"
    );
}

#[test]
fn mysql_refuses_a_key_over_a_named_column_it_cannot_bound() {
    let on = |column: &'static str| {
        [
            Plan::new().create_index(Index::new(
                "notes_key",
                NOTES,
                [IndexColumn::untyped(column)],
            )),
            Plan::new().add_constraint(
                NOTES,
                Unique::new("notes_key", [IndexColumn::untyped(column)]),
            ),
        ]
    };

    for key in on("title") {
        let error = refusal(Engine::MySql, &[both(), key.clone()]);

        assert!(cause(&error).contains("`title`"), "{error}");
        fold(Engine::Postgres, &[both(), key]);
    }

    for key in on("author_id") {
        fold(Engine::MySql, &[both(), key]);
    }
}
