//! Renderings that depend on more than the statement's shape: a parameter
//! rendered twice and a lowering that reads its arguments.

use rupa_core::dialect::{MySql, Postgres};
use rupa_core::ir::{
    BinOp, ColumnRef, Direction, DslCall, DslFnDef, ExprNode, FromClause, OrderBy, Select,
    Statement, TableRef,
};
use rupa_core::{Dialect, DslError, Value};
use rupa_sql::{RenderCache, render};

use super::{check, select_a_where, stats};

/// MySQL emulates `NULLS LAST` by rendering a sort key twice, so a parameter
/// inside it fills two placeholders.
#[test]
fn a_parameter_rendered_twice_is_bound_twice() {
    let order = |n: i64| {
        Statement::Select(Select {
            from: FromClause::Table(TableRef::new("t")),
            projection: vec![ExprNode::Column(ColumnRef::new("a"))],
            filter: None,
            group_by: Vec::new(),
            having: None,
            order_by: vec![OrderBy {
                expr: ExprNode::Binary(
                    BinOp::Eq,
                    Box::new(ExprNode::Column(ColumnRef::new("a"))),
                    Box::new(ExprNode::Value(Value::I64(n))),
                ),
                direction: Direction::Asc,
            }],
            limit: None,
            offset: None,
        })
    };
    let cache = RenderCache::new(8);
    check(&cache, &order(1), &MySql);
    let hit = cache.render(&order(2), &MySql).unwrap();
    assert_eq!(hit.params, [Value::I64(2), Value::I64(2)]);
    check(&cache, &order(3), &MySql);
}

/// A lowering that picks its SQL by looking at its second argument, which it
/// can only see when that is a constant of the statement.
fn lower_eq_or_any(_: &dyn Dialect, mut args: Vec<ExprNode>) -> Result<ExprNode, DslError> {
    let value = args.pop().unwrap();
    let column = args.pop().unwrap();
    Ok(match value {
        ExprNode::Const(Value::Text(s)) if s == "*" => ExprNode::Const(Value::Bool(true)),
        value => ExprNode::Binary(BinOp::Eq, Box::new(column), Box::new(value)),
    })
}
static EQ_OR_ANY: DslFnDef = DslFnDef::new("eq_or_any", lower_eq_or_any);

/// `SELECT a FROM t WHERE eq_or_any(a, <arg>)`.
fn eq_or_any(arg: ExprNode) -> Statement {
    select_a_where(ExprNode::Dsl(DslCall {
        def: &EQ_OR_ANY,
        args: vec![ExprNode::Column(ColumnRef::new("a")), arg],
    }))
}

#[test]
fn constant_dependent_lowerings_get_separate_shapes() {
    let q = |v: &str| eq_or_any(ExprNode::Const(Value::Text(v.into())));
    // Room for both shapes even in one shard: which shard a shape lands in
    // depends on string addresses, so it changes from run to run.
    let cache = RenderCache::new(64);
    for v in ["x", "*", "y", "*"] {
        check(&cache, &q(v), &Postgres);
    }

    assert_eq!(stats(&cache), (2, 2, 0));
}

#[test]
fn a_lowering_never_sees_a_bound_value() {
    let q = |v: &str| eq_or_any(ExprNode::Value(Value::Text(v.into())));
    let cache = RenderCache::new(64);
    for v in ["x", "*", "y"] {
        check(&cache, &q(v), &Postgres);
    }

    let star = render(&q("*"), &Postgres).unwrap();

    assert_eq!(star.sql, r#"SELECT "a" FROM "t" WHERE "a" = $1"#);
    assert_eq!(star.params, [Value::Text("*".into())]);
    assert_eq!(stats(&cache), (2, 1, 0));
}
