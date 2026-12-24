//! DSL function definitions and calls.
//!
//! A lowering sees the statement's structure and its constants, never a
//! bound value: [`DslCall::lower`] hands it every [`ExprNode::Value`] as an
//! [`ExprNode::Param`] slot and puts the values back into what it returns.
//! So a statement lowers the same way whatever values it is run with, which
//! lets it be rendered once and bound many times.

use std::fmt;

use bytes::Bytes;

use super::{ExprNode, Slot};
use crate::dialect::Dialect;
use crate::error::{DecodeError, DslError};
use crate::value::{ScalarColumn, SqlType, Value};

#[cfg(test)]
mod tests;

/// Lowers a DSL call for a concrete dialect. This is the `#[dsl::function]` body.
pub type LowerFn = fn(&dyn Dialect, Vec<ExprNode>) -> Result<ExprNode, DslError>;
/// Evaluates a DSL call over values, for the memory backend.
pub type EvalFn = fn(&[Value]) -> Result<Value, DslError>;

/// Static definition of a DSL function.
///
/// A call in an index expression or condition is recorded in the migration
/// checksum by its lowerings, so changing how the function lowers changes
/// the checksum of every applied plan that uses it.
///
/// Built with [`new`](Self::new) in a `static`; `#[dsl::function]` writes
/// one for each function.
///
/// ```
/// use rupa_core::ir::{DslFnDef, ExprNode};
/// use rupa_core::{Dialect, DslError};
///
/// fn lower(_: &dyn Dialect, mut args: Vec<ExprNode>) -> Result<ExprNode, DslError> {
///     Ok(ExprNode::Call("abs", vec![args.remove(0)]))
/// }
///
/// static ABS: DslFnDef = DslFnDef::new("abs", lower);
///
/// assert_eq!(ABS.name(), "abs");
/// ```
#[non_exhaustive]
pub struct DslFnDef {
    /// The function's name, for errors.
    pub name: &'static str,
    /// Lowers a call to plain IR for a dialect.
    pub lower: LowerFn,
    /// Evaluates a call on values, for the memory backend.
    pub eval: Option<EvalFn>,
}

impl DslFnDef {
    /// A function named `name` (for errors), lowered by `lower`, without an
    /// evaluator for the memory backend.
    pub const fn new(name: &'static str, lower: LowerFn) -> Self {
        Self {
            name,
            lower,
            eval: None,
        }
    }

    /// The same function, evaluated on the memory backend by `eval`.
    pub const fn with_eval(mut self, eval: EvalFn) -> Self {
        self.eval = Some(eval);

        self
    }

    /// The function's name.
    pub const fn name(&self) -> &'static str {
        self.name
    }
}

impl fmt::Debug for DslFnDef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DslFnDef")
            .field("name", &self.name)
            .field("eval", &self.eval.is_some())
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone)]
/// A call of a DSL function.
pub struct DslCall {
    /// The function.
    pub def: &'static DslFnDef,
    /// The arguments.
    pub args: Vec<ExprNode>,
}

impl DslCall {
    /// Lowers the call to plain IR for `dialect`.
    ///
    /// The lowering gets the arguments with every bound value
    /// ([`ExprNode::Value`]) replaced by a [`ExprNode::Param`] slot past the
    /// slots the arguments use, so it can't choose its SQL by a value. The
    /// values are put back into what it returns, wherever it placed those
    /// slots. Constants ([`ExprNode::Const`]) are passed as they are.
    pub fn lower(&self, dialect: &dyn Dialect) -> Result<ExprNode, DslError> {
        let mut args = self.args.clone();
        let mut hidden = Hidden::past(&args);

        for arg in &mut args {
            hidden.mask(arg);
        }

        let mut lowered = (self.def.lower)(dialect, args)?;

        if !hidden.values.is_empty() {
            hidden.restore(&mut lowered);
        }

        Ok(lowered)
    }
}

impl PartialEq for DslCall {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.def, other.def) && self.args == other.args
    }
}

/// The bound values of a call's arguments, while its lowering runs: value
/// `i` stands in the arguments as slot `first + i`.
struct Hidden {
    first: u32,
    values: Vec<Value>,
}

impl Hidden {
    /// Hides values in slots past every slot `args` use.
    fn past(args: &[ExprNode]) -> Self {
        let first = args
            .iter()
            .filter_map(max_slot)
            .max()
            .map_or(0, |slot| u32::from(slot.0) + 1);

        Self {
            first,
            values: Vec::new(),
        }
    }

    /// Replaces every bound value in `node` with its slot. Past `u16::MAX`
    /// slots the value stays in place: no statement binds that many.
    fn mask(&mut self, node: &mut ExprNode) {
        if matches!(node, ExprNode::Value(_)) {
            let index = u32::try_from(self.values.len())
                .ok()
                .and_then(|n| u16::try_from(self.first + n).ok());

            if let Some(slot) = index
                && let ExprNode::Value(value) = std::mem::replace(node, ExprNode::Param(Slot(slot)))
            {
                self.values.push(value);
            }

            return;
        }

        node.children_mut(|child| self.mask(child));
    }

    /// Puts the hidden values back where the lowering placed their slots.
    fn restore(&self, node: &mut ExprNode) {
        if let ExprNode::Param(slot) = node {
            let hidden = u32::from(slot.0)
                .checked_sub(self.first)
                .and_then(|i| self.values.get(i as usize));

            if let Some(value) = hidden {
                *node = ExprNode::Value(value.clone());
            }

            return;
        }

        node.children_mut(|child| self.restore(child));
    }
}

/// The highest slot `node` uses.
fn max_slot(node: &ExprNode) -> Option<Slot> {
    let mut max = match node {
        ExprNode::Param(slot) => Some(*slot),
        _ => None,
    };

    let _ = node.try_children(|child| {
        max = max.max(max_slot(child));

        Ok::<(), ()>(())
    });

    max
}

/// A constant argument of a DSL function: a parameter of a
/// `#[dsl::function]` that isn't an `Expr<T>`. The call stores it as an
/// [`ExprNode::Const`], part of the statement, which the lowering reads back
/// with its Rust type. Not public API: `#[dsl::function]` uses it.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` can't be a parameter of a DSL function",
    label = "neither an `Expr<T>` nor a constant",
    note = "a parameter is an expression, `Expr<T>`, or a constant of the statement: `&str`, `&[u8]` or a column type such as `i64` or `String`"
)]
pub trait DslConstant<'a>: Sized {
    /// The constant's value.
    fn to_constant(&self) -> Value;

    /// The constant back from its node, for the lowering.
    fn from_constant(node: &'a ExprNode, function: &'static str) -> Result<Self, DslError>;
}

/// The value of a constant argument's node.
fn constant<'a>(node: &'a ExprNode, function: &'static str) -> Result<&'a Value, DslError> {
    match node {
        ExprNode::Const(value) => Ok(value),
        _ => Err(DslError::NotConstant { function }),
    }
}

impl<'a> DslConstant<'a> for &'a str {
    fn to_constant(&self) -> Value {
        Value::Text((*self).to_owned())
    }

    fn from_constant(node: &'a ExprNode, function: &'static str) -> Result<Self, DslError> {
        match constant(node, function)? {
            Value::Text(text) => Ok(text),
            other => Err(DslError::Constant {
                function,
                source: DecodeError::type_mismatch(SqlType::Text, other),
            }),
        }
    }
}

impl<'a> DslConstant<'a> for &'a [u8] {
    fn to_constant(&self) -> Value {
        Value::Bytes(Bytes::copy_from_slice(self))
    }

    fn from_constant(node: &'a ExprNode, function: &'static str) -> Result<Self, DslError> {
        match constant(node, function)? {
            Value::Bytes(bytes) => Ok(bytes),
            other => Err(DslError::Constant {
                function,
                source: DecodeError::type_mismatch(SqlType::Bytes, other),
            }),
        }
    }
}

impl<T: ScalarColumn> DslConstant<'_> for T {
    fn to_constant(&self) -> Value {
        self.to_value()
    }

    fn from_constant(node: &ExprNode, function: &'static str) -> Result<Self, DslError> {
        T::from_value(constant(node, function)?.clone())
            .map_err(|source| DslError::Constant { function, source })
    }
}
