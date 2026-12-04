//! A query used as an expression: [`ExprNode::Subquery`](super::ExprNode::Subquery).

use super::{ExprNode, Statement};
use crate::value::SqlType;

/// A query used as an expression: `EXISTS (..)`, `x IN (..)`, or the
/// scalar `(..)`. The query is a nested statement with sources of its own:
/// its columns name its sources, not the enclosing statement's.
///
/// The query is a [`Statement::Select`], or [`Statement::Raw`] SQL;
/// renderers and the memory backend refuse any other statement.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Subquery {
    kind: SubqueryKind,
    query: Statement,
}

impl Subquery {
    /// `query`, used as `kind`.
    pub fn new(kind: SubqueryKind, query: Statement) -> Self {
        Self { kind, query }
    }

    /// What the subquery tests or yields.
    pub fn kind(&self) -> &SubqueryKind {
        &self.kind
    }

    /// The nested statement.
    pub fn query(&self) -> &Statement {
        &self.query
    }

    /// What the subquery tests or yields, mutably.
    pub fn kind_mut(&mut self) -> &mut SubqueryKind {
        &mut self.kind
    }

    /// The nested statement, mutably.
    pub fn query_mut(&mut self) -> &mut Statement {
        &mut self.query
    }
}

/// What a [`Subquery`] tests or yields.
///
/// Deliberately exhaustive, like [`FromClause`](super::FromClause): a new
/// kind must break every renderer's match.
#[derive(Debug, Clone, PartialEq)]
pub enum SubqueryKind {
    /// `EXISTS (query)`: whether the query yields a row.
    Exists,
    /// `NOT EXISTS (query)`.
    NotExists,
    /// `(query)`: the one value of the query's one row, of type `.0`;
    /// `NULL` when it yields no row, an error when it yields more than one.
    Scalar(SqlType),
    /// `expr IN (query)`: the query yields one column, tested like an `IN`
    /// list, with SQL's `NULL` semantics.
    In(ExprNode),
    /// `expr NOT IN (query)`: `NULL`, not `TRUE`, when the query yields a
    /// `NULL` and no match.
    NotIn(ExprNode),
}

impl SubqueryKind {
    /// The expression an `IN` or `NOT IN` tests.
    pub fn tested(&self) -> Option<&ExprNode> {
        match self {
            SubqueryKind::In(expr) | SubqueryKind::NotIn(expr) => Some(expr),
            SubqueryKind::Exists | SubqueryKind::NotExists | SubqueryKind::Scalar(_) => None,
        }
    }

    /// The expression an `IN` or `NOT IN` tests, mutably.
    pub fn tested_mut(&mut self) -> Option<&mut ExprNode> {
        match self {
            SubqueryKind::In(expr) | SubqueryKind::NotIn(expr) => Some(expr),
            SubqueryKind::Exists | SubqueryKind::NotExists | SubqueryKind::Scalar(_) => None,
        }
    }
}
