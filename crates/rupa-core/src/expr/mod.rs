//! Typed expressions over the untyped IR.
//!
//! `Expr<T, S>` is an [`ExprNode`](crate::ir::ExprNode) tagged with the Rust type it evaluates to
//! and the table it reads, its [scope](crate::scope). Comparisons take
//! `impl IntoExpr<Base>` where `Base` is the column type with nullability
//! stripped (`i64` for both `i64` and `Option<i64>`). That way a parameter's
//! type is checked against its column by the compiler, and the operands'
//! scopes are [merged](crate::scope::Merge), so one expression can't mix two tables.

pub mod collection;
mod condition;
mod in_list;
mod json;
mod operand;
mod ops;
mod typed;

pub use condition::IntoCondition;
pub use in_list::{InList, in_items};
pub use json::{JsonPath, json};
pub use operand::{IntoExpr, IntoOperand, bind};
pub use ops::{CastTarget, ExprOps};
pub use typed::Expr;

pub(crate) use ops::Base;
