use std::cell::RefCell;

use super::*;
use crate::dialect::Postgres;
use crate::ir::ColumnRef;

thread_local! {
    /// The arguments the last lowering of [`SEEN`] on this thread was given.
    static ARGS: RefCell<Vec<ExprNode>> = const { RefCell::new(Vec::new()) };
}

/// Records its arguments and returns them as a call.
fn record(_: &dyn Dialect, args: Vec<ExprNode>) -> Result<ExprNode, DslError> {
    ARGS.with(|seen| *seen.borrow_mut() = args.clone());

    Ok(ExprNode::Call("f", args))
}

static SEEN: DslFnDef = DslFnDef::new("seen", record);

fn text(s: &str) -> Value {
    Value::Text(s.to_owned())
}

fn lower_and_record(args: Vec<ExprNode>) -> (Vec<ExprNode>, ExprNode) {
    let call = DslCall { def: &SEEN, args };

    let lowered = call.lower(&Postgres).expect("lowers");
    let seen = ARGS.with(|seen| seen.borrow().clone());

    (seen, lowered)
}

#[test]
fn a_lowering_sees_bound_values_as_slots_and_gets_them_back() {
    let column = ExprNode::Column(ColumnRef::new("a"));
    let args = vec![column.clone(), ExprNode::Value(text("x"))];

    let (seen, lowered) = lower_and_record(args.clone());

    assert_eq!(seen, vec![column, ExprNode::Param(Slot(0))]);
    assert_eq!(lowered, ExprNode::Call("f", args));
}

#[test]
fn hidden_values_take_slots_past_the_call_s_own() {
    let args = vec![
        ExprNode::Param(Slot(3)),
        ExprNode::Binary(
            crate::ir::BinOp::Eq,
            Box::new(ExprNode::Value(text("x"))),
            Box::new(ExprNode::Value(text("y"))),
        ),
    ];

    let (seen, lowered) = lower_and_record(args.clone());

    assert_eq!(
        seen,
        vec![
            ExprNode::Param(Slot(3)),
            ExprNode::Binary(
                crate::ir::BinOp::Eq,
                Box::new(ExprNode::Param(Slot(4))),
                Box::new(ExprNode::Param(Slot(5))),
            ),
        ]
    );
    assert_eq!(lowered, ExprNode::Call("f", args));
}

#[test]
fn constants_reach_the_lowering_as_they_are() {
    let args = vec![ExprNode::Const(text("$.")), ExprNode::Param(Slot(0))];

    let (seen, lowered) = lower_and_record(args.clone());

    assert_eq!(seen, args);
    assert_eq!(lowered, ExprNode::Call("f", args));
}

#[test]
fn constants_read_back_with_their_rust_type() {
    let text_node = ExprNode::Const(text("$."));
    let number = ExprNode::Const(Value::I64(7));
    let bound = ExprNode::Value(text("x"));

    let read_text = <&str as DslConstant<'_>>::from_constant(&text_node, "f");
    let read_number = <i64 as DslConstant<'_>>::from_constant(&number, "f");
    let wrong_type = <i64 as DslConstant<'_>>::from_constant(&text_node, "f");
    let not_constant = <&str as DslConstant<'_>>::from_constant(&bound, "f");

    assert_eq!(read_text.unwrap(), "$.");
    assert_eq!(read_number.unwrap(), 7);
    assert!(matches!(
        wrong_type,
        Err(DslError::Constant { function: "f", .. })
    ));
    assert!(matches!(
        not_constant,
        Err(DslError::NotConstant { function: "f" })
    ));
}
