use rupa_core::ir::{
    BinOp, ExprNode, FromClause, Select, Statement, Subquery, SubqueryKind, TableRef, UnOp,
};
use rupa_core::schema::DdlExpr;

use super::expressions::{DIALECTS, SCOPE, binary, column, on_expression, param, partial, refused};
use super::*;
use crate::ExprRefusal;

fn scoped(node: ExprNode) -> DdlExpr {
    DdlExpr {
        node,
        scope: Some(SCOPE),
    }
}

fn legacy_is_null() -> ExprNode {
    ExprNode::Unary(UnOp::IsNull, Box::new(column("legacy_flag")))
}

fn small() -> ExprNode {
    binary(BinOp::Lt, column("n"), param(Value::I32(10)))
}

#[test]
fn repeated_filters_are_parenthesized_and_anded_in_order() {
    let index = partial(legacy_is_null()).filter(DdlExpr::new(small()));

    assert_eq!(
        render_schema(&SchemaOp::CreateIndex(index), &Sqlite)
            .as_deref()
            .unwrap(),
        r#"CREATE INDEX "app"."notes_partial" ON "notes" ("title") WHERE ("legacy_flag" IS NULL) AND ("n" < 10)"#
    );
}

#[test]
fn an_unchecked_filter_stays_unchecked_beside_a_checked_one() {
    let index = partial(legacy_is_null()).filter(scoped(small()));

    assert!(
        render_schema(&SchemaOp::CreateIndex(index), &Postgres).is_ok(),
        "legacy_flag is outside SCOPE but its filter is unchecked"
    );
}

#[test]
fn a_checked_filter_is_checked_against_its_own_scope() {
    let index = partial(legacy_is_null()).filter(scoped(binary(
        BinOp::Eq,
        column("price"),
        param(Value::I32(1)),
    )));

    assert_eq!(
        schema_error(render_schema(&SchemaOp::CreateIndex(index), &Postgres)),
        refused(
            "notes_partial",
            DialectId::Postgres,
            ExprRefusal::Column {
                column: "price",
                table: None,
                expected: NOTES
            }
        )
    );
}

#[test]
fn a_subquery_is_refused_in_an_index_expression() {
    let query = Statement::Select(Select {
        from: FromClause::Table(TableRef::new("tags")),
        projection: vec![column("note_id")],
        filter: None,
        group_by: Vec::new(),
        having: None,
        order_by: Vec::new(),
        limit: None,
        offset: None,
    });
    let subquery = ExprNode::Subquery(Box::new(Subquery::new(SubqueryKind::Exists, query)));
    let index = on_expression(subquery);

    for (dialect, rendered) in DIALECTS.into_iter().zip(all(&SchemaOp::CreateIndex(index))) {
        assert_eq!(
            schema_error(rendered),
            refused("notes_expr", dialect, ExprRefusal::Subquery),
            "{dialect:?}"
        );
    }
}
