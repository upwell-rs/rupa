use rupa_core::Value;
use rupa_core::custom::{CompositeField, CompositeValue, EnumLabel, TypeName};
use rupa_core::dialect::{Dialect, MySql, Postgres, Sqlite};
use rupa_core::ir::UnOp;
use rupa_core::ir::{
    ColumnRef, FromClause, Select, Slot, Statement, Subquery, SubqueryKind, TableRef,
};
use rupa_core::schema::ColumnType;

use super::*;
use crate::{prepare, render};

/// A named enum whose name needs quoting.
static STATUS: CustomType = CustomType::enumeration(&["new", "On Hold"]).named(TypeName::new(
    Some("Order Types"),
    "order \"status\"",
    "\"Order Types\".\"order \"\"status\"\"\"",
));

/// An enum without a PostgreSQL type.
static SIZE: CustomType = CustomType::enumeration(&["small", "large"]);

/// `"status"` cast to [`STATUS`].
const CAST_STATUS: &str = r#"CAST("status" AS "Order Types"."order ""status""")"#;

fn column(name: &'static str) -> ExprNode {
    ExprNode::Column(ColumnRef::new(name))
}

fn marked(name: &'static str, ty: &'static CustomType) -> ExprNode {
    ExprNode::of_type(column(name), SqlType::Custom(ty))
}

fn label(ty: &'static CustomType, position: u32) -> ExprNode {
    ExprNode::Value(Value::Enum(EnumLabel::new(ty, position)))
}

fn binary(op: BinOp, l: ExprNode, r: ExprNode) -> ExprNode {
    ExprNode::Binary(op, Box::new(l), Box::new(r))
}

fn among(expr: ExprNode, list: Vec<ExprNode>, negated: bool) -> ExprNode {
    ExprNode::In {
        expr: Box::new(expr),
        list,
        negated,
    }
}

fn select(projection: Vec<ExprNode>, filter: ExprNode) -> Statement {
    Statement::Select(Select {
        from: FromClause::Table(TableRef::new("orders")),
        projection,
        filter: Some(filter),
        group_by: Vec::new(),
        having: None,
        order_by: Vec::new(),
        limit: None,
        offset: None,
    })
}

/// The `WHERE` condition of a select filtered by `filter`, on `dialect`.
fn condition(filter: ExprNode, dialect: &dyn Dialect) -> String {
    let rendered = render(&select(vec![column("id")], filter), dialect).expect("renders");
    let (_, condition) = rendered.sql.split_once(" WHERE ").expect("a filter");

    condition.to_owned()
}

/// Every comparison with a named enum casts its operands that are no
/// value to the type, so a column of a domain over it compares; values
/// stay placeholders.
#[test]
fn comparisons_cast_what_is_no_value_to_the_named_type() {
    let row = || vec![column("id"), marked("status", &STATUS)];
    let cases = [
        (
            "a column and a label",
            binary(BinOp::Eq, marked("status", &STATUS), label(&STATUS, 0)),
            format!("{CAST_STATUS} OPERATOR(pg_catalog.=) $1"),
        ),
        (
            "a label first",
            binary(BinOp::Ne, label(&STATUS, 1), marked("status", &STATUS)),
            format!("$1 OPERATOR(pg_catalog.<>) {CAST_STATUS}"),
        ),
        (
            "two columns, one unmarked as in a relation join",
            binary(BinOp::Eq, marked("previous", &STATUS), column("status")),
            format!(
                r#"CAST("previous" AS "Order Types"."order ""status""") OPERATOR(pg_catalog.=) {CAST_STATUS}"#
            ),
        ),
        (
            "an unmarked column and a label, as an id given",
            binary(BinOp::Eq, column("status"), label(&STATUS, 0)),
            format!("{CAST_STATUS} OPERATOR(pg_catalog.=) $1"),
        ),
        (
            "IN",
            among(
                marked("status", &STATUS),
                vec![label(&STATUS, 0), label(&STATUS, 1)],
                false,
            ),
            format!(
                "({CAST_STATUS} OPERATOR(pg_catalog.=) $1 OR {CAST_STATUS} OPERATOR(pg_catalog.=) $2)"
            ),
        ),
        (
            "NOT IN",
            among(marked("status", &STATUS), vec![label(&STATUS, 0)], true),
            format!("({CAST_STATUS} OPERATOR(pg_catalog.<>) $1)"),
        ),
        (
            "a row IN",
            ExprNode::RowIn {
                left: row(),
                rows: vec![vec![ExprNode::Value(Value::I64(1)), label(&STATUS, 0)]],
            },
            format!(r#"(("id", {CAST_STATUS}) OPERATOR(pg_catalog.=) ($1, $2))"#),
        ),
        (
            "a row comparison",
            ExprNode::RowCompare {
                op: BinOp::Eq,
                left: row(),
                right: vec![column("id"), column("status")],
            },
            format!(r#"("id", {CAST_STATUS}) OPERATOR(pg_catalog.=) ("id", {CAST_STATUS})"#),
        ),
        (
            "an operand cast already",
            binary(
                BinOp::Eq,
                ExprNode::Cast(Box::new(column("status")), SqlType::Custom(&STATUS)),
                marked("previous", &STATUS),
            ),
            format!(
                r#"{CAST_STATUS} OPERATOR(pg_catalog.=) CAST("previous" AS "Order Types"."order ""status""")"#
            ),
        ),
    ];

    for (case, filter, expected) in cases {
        assert_eq!(condition(filter, &Postgres), expected, "{case}");
    }
}

/// `IN` a query casts the tested operand and the query's column, which may
/// be of a domain too.
#[test]
fn an_in_query_casts_both_sides() {
    let query = select(
        vec![column("status")],
        binary(BinOp::Eq, column("id"), ExprNode::Value(Value::I64(1))),
    );
    let filter = ExprNode::Subquery(Box::new(Subquery::new(
        SubqueryKind::NotIn(marked("status", &STATUS)),
        query,
    )));

    assert_eq!(
        condition(filter, &Postgres),
        format!(
            r#"{CAST_STATUS} OPERATOR(pg_catalog.<>) ALL (SELECT {CAST_STATUS} FROM "orders" WHERE "id" = $1)"#
        )
    );
}

/// A statement built once keeps its slot a bare placeholder, whose type
/// PostgreSQL takes from the cast column.
#[test]
fn a_slot_stays_a_placeholder() {
    let filter = binary(
        BinOp::Eq,
        marked("status", &STATUS),
        ExprNode::Param(Slot(0)),
    );
    let prepared = prepare(&select(vec![column("id")], filter), &Postgres).expect("prepares");

    assert!(
        prepared
            .sql()
            .ends_with(&format!("WHERE {CAST_STATUS} OPERATOR(pg_catalog.=) $1")),
        "{}",
        prepared.sql()
    );
}

/// Built-in types, an enum without a PostgreSQL type, and the dialects
/// without named types compare bare, as before.
#[test]
fn other_comparisons_stay_bare() {
    let cases: [(&str, ExprNode, &dyn Dialect, &str); 4] = [
        (
            "a built-in type",
            binary(BinOp::Eq, column("id"), ExprNode::Value(Value::I64(1))),
            &Postgres,
            r#""id" = $1"#,
        ),
        (
            "an unnamed enum",
            binary(BinOp::Eq, marked("size", &SIZE), label(&SIZE, 0)),
            &Postgres,
            r#""size" = $1"#,
        ),
        (
            "MySQL",
            binary(BinOp::Eq, marked("status", &STATUS), label(&STATUS, 0)),
            &MySql,
            "`status` = ?",
        ),
        (
            "SQLite",
            among(marked("status", &STATUS), vec![label(&STATUS, 0)], false),
            &Sqlite,
            r#""status" IN (?)"#,
        ),
    ];

    for (case, filter, dialect, expected) in cases {
        assert_eq!(condition(filter, dialect), expected, "{case}");
    }
}

/// A composite type whose name needs quoting.
static POINT: CustomType = CustomType::composite(
    TypeName::new(Some("Geo Types"), "point", r#""Geo Types"."point""#),
    &[
        CompositeField::new("x", SqlType::I32, ColumnType::from_sql(SqlType::I32)),
        CompositeField::new("y", SqlType::I32, ColumnType::from_sql(SqlType::I32)),
    ],
);

/// `"at"` cast to [`POINT`].
const CAST_AT: &str = r#"CAST("at" AS "Geo Types"."point")"#;

fn point(x: i32, y: i32) -> ExprNode {
    ExprNode::Value(Value::Composite(CompositeValue::new(
        &POINT,
        vec![Value::I32(x), Value::I32(y)],
    )))
}

/// A composite value is cast too, a bound one and a slot: uncast,
/// PostgreSQL would take it for an anonymous `record`.
#[test]
fn a_composite_value_is_cast_to_its_type() {
    let cases = [
        (
            "eq",
            binary(BinOp::Eq, marked("at", &POINT), point(1, 2)),
            format!(r#"{CAST_AT} OPERATOR(pg_catalog.=) CAST($1 AS "Geo Types"."point")"#),
        ),
        (
            "not_in",
            among(marked("at", &POINT), vec![point(1, 2), point(3, 4)], true),
            format!(
                r#"({CAST_AT} OPERATOR(pg_catalog.<>) CAST($1 AS "Geo Types"."point") AND {CAST_AT} OPERATOR(pg_catalog.<>) CAST($2 AS "Geo Types"."point"))"#
            ),
        ),
    ];
    let slot = binary(BinOp::Eq, marked("at", &POINT), ExprNode::Param(Slot(0)));
    let prepared = prepare(&select(vec![column("id")], slot), &Postgres).expect("prepares");

    for (case, filter, expected) in cases {
        assert_eq!(condition(filter, &Postgres), expected, "{case}");
    }

    assert!(
        prepared.sql().ends_with(&format!(
            r#"WHERE {CAST_AT} OPERATOR(pg_catalog.=) CAST($1 AS "Geo Types"."point")"#
        )),
        "{}",
        prepared.sql()
    );
}

/// `IS NULL` of a composite asks whether the value is `NULL`, not whether
/// all its fields are, as PostgreSQL's own test would.
#[test]
fn a_composite_null_test_is_of_the_value() {
    let test = |op| ExprNode::Unary(op, Box::new(marked("at", &POINT)));

    assert_eq!(
        condition(test(UnOp::IsNull), &Postgres),
        r#""at" IS NOT DISTINCT FROM NULL"#
    );
    assert_eq!(
        condition(test(UnOp::IsNotNull), &Postgres),
        r#""at" IS DISTINCT FROM NULL"#
    );
    assert_eq!(condition(test(UnOp::IsNull), &MySql), "`at` IS NULL");
}
