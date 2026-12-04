//! Columns of enclosing statements ([`ColumnRef::depth`]): which subqueries
//! are correlated, and which statements their columns read.

use super::{ColumnRef, ConflictAction, Delete, ExprNode, FromClause, Select, Statement, Subquery};
use super::{Insert, Update};

impl Subquery {
    /// Whether the nested statement reads a column of a statement it is
    /// nested in ([`ColumnRef::depth`]): a correlated subquery, which runs
    /// once per row of the enclosing statement. The expression an `IN`
    /// tests belongs to the enclosing statement and doesn't count.
    pub fn is_correlated(&self) -> bool {
        self.query()
            .try_exprs(|node| {
                nested_columns(node, 0, &mut |column, level| match column.depth > level {
                    true => Err(()),
                    false => Ok(()),
                })
            })
            .is_err()
    }
}

impl Statement {
    /// Whether a subquery nested in this statement reads one of its
    /// columns: rendering gives such a statement's sources aliases.
    pub fn is_correlation_target(&self) -> bool {
        self.try_exprs(read_from_subqueries).is_err()
    }

    /// Calls `f` on each expression of the statement, stopping at the
    /// first error: a select's projection, join conditions, filter, keys,
    /// `HAVING`, ordering and paging; an insert's values and conflict
    /// assignments; an update's assignments and filter; a delete's filter.
    pub(crate) fn try_exprs<E>(&self, f: impl FnMut(&ExprNode) -> Result<(), E>) -> Result<(), E> {
        match self {
            Statement::Select(s) | Statement::Exists(s) | Statement::Count(s) => s.try_exprs(f),
            Statement::Insert(insert) => insert.try_exprs(f),
            Statement::Update(update) => update.try_exprs(f),
            Statement::Delete(delete) => delete.try_exprs(f),
            Statement::Raw(_) | Statement::ApplySecurity(_) | Statement::Lock(_) => Ok(()),
        }
    }
}

impl Select {
    /// [`Statement::is_correlation_target`] for a select.
    pub fn is_correlation_target(&self) -> bool {
        self.try_exprs(read_from_subqueries).is_err()
    }

    fn try_exprs<E>(&self, mut f: impl FnMut(&ExprNode) -> Result<(), E>) -> Result<(), E> {
        self.projection.iter().try_for_each(&mut f)?;
        if let FromClause::Join { joins, .. } = &self.from {
            joins.iter().try_for_each(|join| f(&join.on))?;
        }

        self.filter.iter().try_for_each(&mut f)?;
        self.group_by.iter().try_for_each(&mut f)?;
        self.having.iter().try_for_each(&mut f)?;
        self.order_by.iter().try_for_each(|order| f(&order.expr))?;
        self.limit.iter().chain(&self.offset).try_for_each(f)
    }
}

impl Insert {
    fn try_exprs<E>(&self, mut f: impl FnMut(&ExprNode) -> Result<(), E>) -> Result<(), E> {
        self.rows.iter().flatten().try_for_each(&mut f)?;
        match self.on_conflict.as_ref().map(|conflict| &conflict.action) {
            Some(ConflictAction::Update(set)) => set.iter().try_for_each(|(_, value)| f(value)),
            Some(ConflictAction::Nothing) | None => Ok(()),
        }
    }
}

impl Update {
    /// [`Statement::is_correlation_target`] for an update.
    pub fn is_correlation_target(&self) -> bool {
        self.try_exprs(read_from_subqueries).is_err()
    }

    fn try_exprs<E>(&self, mut f: impl FnMut(&ExprNode) -> Result<(), E>) -> Result<(), E> {
        self.set.iter().try_for_each(|(_, value)| f(value))?;
        self.filter.iter().try_for_each(f)
    }
}

impl Delete {
    /// [`Statement::is_correlation_target`] for a delete.
    pub fn is_correlation_target(&self) -> bool {
        self.try_exprs(read_from_subqueries).is_err()
    }

    fn try_exprs<E>(&self, f: impl FnMut(&ExprNode) -> Result<(), E>) -> Result<(), E> {
        self.filter.iter().try_for_each(f)
    }
}

/// `Err` when a subquery in `node` reads a column of `node`'s statement.
fn read_from_subqueries(node: &ExprNode) -> Result<(), ()> {
    nested_columns(
        node,
        0,
        &mut |column, level| match level > 0 && column.depth == level {
            true => Err(()),
            false => Ok(()),
        },
    )
}

/// Calls `f` on each column in `node`, with how many statements in from
/// `node`'s statement it stands: `level` for `node`'s own, one more inside
/// each subquery. A column with a `depth` equal to its level reads `node`'s
/// statement; with a greater one, a statement further out.
pub(crate) fn nested_columns<E>(
    node: &ExprNode,
    level: u8,
    f: &mut impl FnMut(ColumnRef, u8) -> Result<(), E>,
) -> Result<(), E> {
    match node {
        ExprNode::Column(column) | ExprNode::JsonPath { column, .. } => f(*column, level),
        ExprNode::Subquery(subquery) => {
            if let Some(tested) = subquery.kind().tested() {
                nested_columns(tested, level, f)?;
            }

            subquery
                .query()
                .try_exprs(|inner| nested_columns(inner, level.saturating_add(1), f))
        }
        _ => node.try_children(|child| nested_columns(child, level, f)),
    }
}
