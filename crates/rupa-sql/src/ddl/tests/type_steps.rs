//! The steps that create, change, rename and drop types: PostgreSQL's
//! statements, and nothing elsewhere.

use rupa_core::SqlType;
use rupa_core::custom::{CompositeField, CustomType, TypeName};
use rupa_core::schema::{TypeChange, TypeKind, TypeRef, ValuePosition};

use super::*;
use crate::test_types::POINT;

/// An enum whose name and labels need quoting.
static STATUS: CustomType = CustomType::enumeration(&["new", "it's \\ done"]).named(TypeName::new(
    Some("sales"),
    "order status",
    r#""sales"."order status""#,
));

/// A composite with a field of [`STATUS`] and a bounded one.
static PARCEL: CustomType = CustomType::composite(
    TypeName::new(None, "parcel", r#""parcel""#),
    &[
        CompositeField::new(
            "status",
            SqlType::Custom(&STATUS),
            ColumnType::Custom(&STATUS),
        ),
        CompositeField::new("label", SqlType::Text, ColumnType::VarChar(40)),
    ],
);

/// A label of 64 bytes, one more than PostgreSQL keeps.
const LONG: &str = "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx";

const ORDER_STATUS: TypeRef = TypeRef::named("order status").in_schema("sales");

const ADDRESS: TypeRef = TypeRef::named("address");

fn alter(ty: TypeRef, change: TypeChange) -> SchemaOp {
    SchemaOp::AlterType { ty, change }
}

fn postgres(op: &SchemaOp) -> String {
    render_schema(op, &Postgres).expect("renders on PostgreSQL")
}

#[test]
fn postgresql_creates_enums_and_composites() {
    assert_eq!(
        postgres(&SchemaOp::CreateType(STATUS)),
        r#"CREATE TYPE "sales"."order status" AS ENUM ('new', E'it''s \\ done')"#
    );
    assert_eq!(
        postgres(&SchemaOp::CreateType(PARCEL)),
        r#"CREATE TYPE "parcel" AS ("status" "sales"."order status", "label" VARCHAR(40))"#
    );
    assert_eq!(
        postgres(&SchemaOp::CreateType(POINT)),
        r#"CREATE TYPE "Geo Types"."point" AS ("x" INTEGER, "y" INTEGER)"#
    );
    assert_eq!(
        postgres(&SchemaOp::CreateType(CustomType::composite(
            TypeName::new(None, "nothing", r#""nothing""#),
            &[],
        ))),
        r#"CREATE TYPE "nothing" AS ()"#
    );
}

#[test]
fn postgresql_changes_an_enum() {
    let cases = [
        (
            TypeChange::AddValue {
                value: "paid",
                position: ValuePosition::Last,
            },
            r#"ALTER TYPE "sales"."order status" ADD VALUE 'paid'"#,
        ),
        (
            TypeChange::AddValue {
                value: "paid",
                position: ValuePosition::Before("new"),
            },
            r#"ALTER TYPE "sales"."order status" ADD VALUE 'paid' BEFORE 'new'"#,
        ),
        (
            TypeChange::AddValue {
                value: "paid",
                position: ValuePosition::After("new"),
            },
            r#"ALTER TYPE "sales"."order status" ADD VALUE 'paid' AFTER 'new'"#,
        ),
        (
            TypeChange::RenameValue {
                from: "new",
                to: "fresh",
            },
            r#"ALTER TYPE "sales"."order status" RENAME VALUE 'new' TO 'fresh'"#,
        ),
    ];

    for (change, expected) in cases {
        assert_eq!(postgres(&alter(ORDER_STATUS, change)), expected);
    }
}

#[test]
fn postgresql_changes_a_composite_without_cascade() {
    let cases = [
        (
            TypeChange::AddAttribute {
                name: "zip",
                ty: ColumnType::VarChar(10),
            },
            r#"ALTER TYPE "address" ADD ATTRIBUTE "zip" VARCHAR(10)"#,
        ),
        (
            TypeChange::RenameAttribute {
                from: "zip",
                to: "postcode",
            },
            r#"ALTER TYPE "address" RENAME ATTRIBUTE "zip" TO "postcode""#,
        ),
        (
            TypeChange::DropAttribute { name: "postcode" },
            r#"ALTER TYPE "address" DROP ATTRIBUTE "postcode""#,
        ),
        (
            TypeChange::AlterAttribute {
                name: "street",
                ty: ColumnType::Text,
            },
            r#"ALTER TYPE "address" ALTER ATTRIBUTE "street" TYPE TEXT"#,
        ),
    ];

    for (change, expected) in cases {
        assert_eq!(postgres(&alter(ADDRESS, change)), expected);
    }
}

#[test]
fn postgresql_renames_and_drops_a_type_without_cascade() {
    let renamed = SchemaOp::RenameType {
        ty: ORDER_STATUS,
        kind: TypeKind::Enum,
        to: "state",
    };
    let dropped = SchemaOp::DropType {
        ty: ADDRESS,
        kind: TypeKind::Composite,
    };

    assert_eq!(
        postgres(&renamed),
        r#"ALTER TYPE "sales"."order status" RENAME TO "state""#
    );
    assert_eq!(postgres(&dropped), r#"DROP TYPE "address""#);
}

#[test]
fn a_composites_step_renders_nothing_without_composite_types() {
    let steps = [
        SchemaOp::CreateType(POINT),
        alter(
            ADDRESS,
            TypeChange::AddAttribute {
                name: "zip",
                ty: ColumnType::Text,
            },
        ),
        alter(
            ADDRESS,
            TypeChange::RenameAttribute {
                from: "zip",
                to: "zip code",
            },
        ),
        alter(
            ADDRESS,
            TypeChange::AlterAttribute {
                name: "zip",
                ty: ColumnType::VarChar(10),
            },
        ),
        alter(ADDRESS, TypeChange::DropAttribute { name: "zip" }),
        SchemaOp::RenameType {
            ty: ADDRESS,
            kind: TypeKind::Composite,
            to: "place",
        },
        SchemaOp::DropType {
            ty: ADDRESS,
            kind: TypeKind::Composite,
        },
    ];

    for step in steps {
        let [_, mysql, sqlite] = ok(&step);

        assert_eq!([mysql.as_str(), sqlite.as_str()], [""; 2], "{step:?}");
    }
}

#[test]
fn an_enums_step_is_empty_without_enum_types() {
    let added = |position| {
        alter(
            ORDER_STATUS,
            TypeChange::AddValue {
                value: "paid",
                position,
            },
        )
    };
    let steps = [
        SchemaOp::CreateType(STATUS),
        added(ValuePosition::Last),
        added(ValuePosition::Before("new")),
        added(ValuePosition::After("new")),
        alter(
            ORDER_STATUS,
            TypeChange::RenameValue {
                from: "new",
                to: "fresh",
            },
        ),
        SchemaOp::RenameType {
            ty: ORDER_STATUS,
            kind: TypeKind::Enum,
            to: "state",
        },
        SchemaOp::DropType {
            ty: ORDER_STATUS,
            kind: TypeKind::Enum,
        },
    ];

    for step in steps {
        let [_, mysql, sqlite] = ok(&step);

        assert_eq!([mysql.as_str(), sqlite.as_str()], [""; 2], "{step:?}");
    }
}

#[test]
fn a_mysql_column_lists_the_labels_earlier_steps_left() {
    const CURRENT: &[&str] = &["first", "it's done"];

    let current: CurrentTypes<'_> =
        &|ty| (ty == ORDER_STATUS).then(|| CurrentType::Enum(CURRENT.to_vec()));
    let column = ColumnDef::new("state", ColumnType::Custom(&STATUS)).nullable();
    let orders = TableRef::new("orders");
    let steps = [
        SchemaOp::CreateTable(Table::at(orders).column(column.clone())),
        SchemaOp::AddColumn {
            table: orders,
            column,
        },
    ];

    for step in steps {
        let mysql = render_schema_with(&step, &MySql, current).expect("renders on MySQL");
        let postgres = render_schema_with(&step, &Postgres, current).expect("renders");

        assert!(mysql.contains("ENUM('first', 'it''s done')"), "{mysql}");
        assert!(postgres.contains(r#""sales"."order status""#), "{postgres}");
    }
}

#[test]
fn only_a_named_enum_or_a_composite_can_be_created() {
    static UNNAMED: CustomType = CustomType::enumeration(&["a"]);
    static TAGS: CustomType = CustomType::array(SqlType::Text, ColumnType::Text);
    static FLAGS: CustomType = CustomType::set(&STATUS);

    for (ty, what) in [
        (UNNAMED, Uncreatable::UnnamedEnum),
        (TAGS, Uncreatable::Array),
        (FLAGS, Uncreatable::Set),
    ] {
        assert_eq!(
            schema_errors(all(&SchemaOp::CreateType(ty))),
            std::array::from_fn(|_| SchemaError::UncreatableType { what }),
        );
    }
}

#[test]
fn labels_postgresql_would_not_keep_are_refused() {
    let cases = [
        (LONG, LabelRefusal::TooLong),
        ("nul \0", LabelRefusal::Literal),
    ];

    for (label, reason) in cases {
        let added = alter(
            ORDER_STATUS,
            TypeChange::AddValue {
                value: label,
                position: ValuePosition::Last,
            },
        );

        assert_eq!(
            schema_error(render_schema(&added, &Postgres)),
            SchemaError::TypeLabel {
                ty: ORDER_STATUS,
                label,
                reason,
            }
        );
    }

    assert!(
        render_schema(
            &alter(
                ORDER_STATUS,
                TypeChange::AddValue {
                    value: &LONG[1..],
                    position: ValuePosition::Last,
                },
            ),
            &Postgres,
        )
        .is_ok(),
        "63 bytes fit"
    );
}
