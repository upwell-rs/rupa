use super::*;
use crate::ir::ColumnRef;

fn column(name: &'static str) -> ExprNode {
    ExprNode::Column(ColumnRef::new(name))
}

fn and(a: ExprNode, b: ExprNode) -> ExprNode {
    ExprNode::Binary(BinOp::And, Box::new(a), Box::new(b))
}

#[test]
fn no_condition_is_true() {
    let conditions = Conditions::new();

    assert_eq!(conditions.finish::<()>().into_node(), always());
}

#[test]
fn conditions_are_anded_in_order() {
    let mut conditions = Conditions::new();

    conditions.and(column("a"));
    conditions.and(column("b"));
    conditions.and(column("c"));

    assert_eq!(
        conditions.finish::<()>().into_node(),
        and(and(column("a"), column("b")), column("c"))
    );
}

#[test]
fn an_empty_filter_adds_nothing() {
    let mut conditions = Conditions::new();

    conditions.and(always());
    conditions.and(column("a"));
    conditions.and(always());

    assert_eq!(conditions.finish::<()>().into_node(), column("a"));
}

#[test]
fn true_is_the_identity_of_and_and_absorbs_or() {
    let empty = || Expr::<bool>::from_node(always());
    let a = || Expr::<bool>::from_node(column("a"));

    assert_eq!(empty().and(a()).into_node(), column("a"));
    assert_eq!(a().and(empty()).into_node(), column("a"));
    assert_eq!(empty().or(a()).into_node(), always());
    assert_eq!(a().or(empty()).into_node(), always());
}
