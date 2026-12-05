//! Statements built once and run many times.
//!
//! A [`StaticQuery`] builds its query the first time it runs, with a
//! parameter slot ([`ExprNode::Param`]) wherever a call's value goes, and
//! keeps it. Each dialect renders it once, to a [`Prepared`]: the SQL and
//! what to bind to each placeholder. A call then only binds its values,
//! borrowed ([`ValueRef`]), and runs: no statement is built, no SQL
//! rendered or looked up by shape, no value copied into a [`Value`].
//!
//! [`ExprNode::Param`]: crate::ir::ExprNode::Param
//! [`ValueRef`]: crate::ValueRef
//! [`Value`]: crate::Value
//!
//! `#[repository]` and `#[query]` write a `StaticQuery` for each method whose
//! statement doesn't depend on the values it is called with; `rupa::verify!`
//! renders all of them for every dialect in a test.
//!
//! Drivers run one through [`Executor::execute_bound`](crate::sync::Executor::execute_bound)
//! (and its async twin). By default that binds the values into a copy of the
//! statement and runs it as any other; a driver that binds values separately
//! overrides it, rendering through `rupa_sql::prepare` and binding
//! [`Prepared::values`].

mod bind;
mod placeholder;
pub(crate) mod row;
mod statement;

pub use bind::Bind;
pub use placeholder::Placeholder;
#[doc(hidden)]
pub use row::RowRefs;
pub use statement::{Bound, Prepared, StatementId, StaticQuery, StaticStatement};

#[cfg(test)]
mod tests;
