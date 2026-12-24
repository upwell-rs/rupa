//! Runtime values. A [`Value`] is the only way data enters a query: the IR
//! holds values only in its parameter nodes (such as
//! [`ExprNode::Value`](crate::ir::ExprNode::Value)), and renderers always
//! emit them as bound parameters.

mod borrowed;
mod dynamic;
mod json;
mod markers;
mod scalar;
mod sql_type;
#[cfg(test)]
mod tests;

pub use borrowed::ValueRef;
pub use dynamic::Value;
pub use json::Json;
pub use markers::{Comparable, Ordered, Text};
pub use scalar::ScalarColumn;
pub use sql_type::SqlType;
