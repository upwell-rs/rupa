//! What a new row holds in an identity column when the application supplies
//! a value for it, and how MySQL finds the row it stored.
//!
//! A supplied value is not always the stored one. MySQL generates an id for
//! a `0` in an `AUTO_INCREMENT` column, unless its `sql_mode` has
//! `NO_AUTO_VALUE_ON_ZERO`; the other dialects store the `0`. MySQL and
//! SQLite generate one for `NULL`. So such a value is read back like one
//! that was left out: `RETURNING` gives whatever was stored, and on MySQL
//! `LAST_INSERT_ID()` does.
//!
//! `LAST_INSERT_ID()` keeps the id of an earlier insert when this one
//! generated none, which would find another row. A `0` is therefore inserted
//! as `LAST_INSERT_ID(0)`. That is still a `0`, and also what
//! `LAST_INSERT_ID()` gives next, unless the insert generates an id.

use std::mem;

use crate::ir::ExprNode;
use crate::value::Value;

use super::keys::Input;

/// The function that gives, and with an argument sets, the connection's last
/// generated id.
const LAST_INSERT_ID: &str = "LAST_INSERT_ID";

/// Whether the database may store another value than `input` in an identity
/// column. A value that is not known yet may turn out to be one of those.
pub(super) fn may_be_replaced(input: &Input) -> bool {
    match input {
        Input::Value(value) => value.is_null() || is_zero(value),
        Input::Stored(_) => true,
    }
}

/// What an identity column of a new row's key equals once MySQL stored it,
/// where the row is inserted with `supplied` in it, if anything. A supplied
/// zero is changed so that the last generated id stands for it too.
pub(super) fn stored_id(supplied: Option<&mut ExprNode>) -> ExprNode {
    let last = ExprNode::Call(LAST_INSERT_ID, Vec::new());
    let Some(node) = supplied else {
        return last;
    };

    match &*node {
        ExprNode::Value(value) if value.is_null() => last,
        ExprNode::Value(value) if is_zero(value) => {
            let zero = mem::replace(node, last.clone());

            *node = ExprNode::Call(LAST_INSERT_ID, vec![zero]);

            last
        }
        supplied => supplied.clone(),
    }
}

fn is_zero(value: &Value) -> bool {
    matches!(value, Value::I16(0) | Value::I32(0) | Value::I64(0))
}
