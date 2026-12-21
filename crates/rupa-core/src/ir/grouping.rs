//! Where aggregates may stand, and what a grouped select may read: checked
//! with the sources ([`Statement::check_sources`](super::Statement::check_sources)),
//! the same way for every backend.

use super::correlation::nested_columns;
use super::{AggregateArg, ColumnRef, ExprNode, FromClause, Select, SourceId};
use crate::error::{Clause, SourceError};

impl ExprNode {
    /// Calls `f` on each direct operand, in order, stopping at the first
    /// error. A subquery's operand is the expression its `IN` tests; its
    /// statement is not an operand, it has sources of its own.
    pub(crate) fn try_children<E>(
        &self,
        mut f: impl FnMut(&ExprNode) -> Result<(), E>,
    ) -> Result<(), E> {
        match self {
            ExprNode::Column(_)
            | ExprNode::Param(_)
            | ExprNode::Value(_)
            | ExprNode::Const(_)
            | ExprNode::JsonPath { .. }
            | ExprNode::Excluded(_) => Ok(()),
            ExprNode::Unary(_, inner)
            | ExprNode::OfType(inner, _)
            | ExprNode::Cast(inner, _)
            | ExprNode::VarCharCast(inner, _) => f(inner),
            ExprNode::Binary(_, left, right) | ExprNode::RawOp(_, left, right) => {
                f(left)?;
                f(right)
            }
            ExprNode::In { expr, list, .. } => {
                f(expr)?;
                list.iter().try_for_each(f)
            }
            ExprNode::RowCompare { left, right, .. } => left.iter().chain(right).try_for_each(f),
            ExprNode::RowIn { left, rows } => {
                left.iter().chain(rows.iter().flatten()).try_for_each(f)
            }
            ExprNode::Call(_, args) => args.iter().try_for_each(f),
            ExprNode::Dsl(call) => call.args.iter().try_for_each(f),
            ExprNode::Aggregate(aggregate) => aggregate.arg.expr().map_or(Ok(()), f),
            ExprNode::Subquery(subquery) => subquery.kind().tested().map_or(Ok(()), f),
        }
    }

    /// Calls `f` on each direct operand, in order, mutably.
    pub(crate) fn children_mut(&mut self, mut f: impl FnMut(&mut ExprNode)) {
        match self {
            ExprNode::Column(_)
            | ExprNode::Param(_)
            | ExprNode::Value(_)
            | ExprNode::Const(_)
            | ExprNode::JsonPath { .. }
            | ExprNode::Excluded(_) => {}
            ExprNode::Unary(_, inner)
            | ExprNode::OfType(inner, _)
            | ExprNode::Cast(inner, _)
            | ExprNode::VarCharCast(inner, _) => f(inner),
            ExprNode::Binary(_, left, right) | ExprNode::RawOp(_, left, right) => {
                f(left);
                f(right);
            }
            ExprNode::In { expr, list, .. } => {
                f(expr);
                list.iter_mut().for_each(f);
            }
            ExprNode::RowCompare { left, right, .. } => {
                left.iter_mut().chain(right).for_each(f);
            }
            ExprNode::RowIn { left, rows } => {
                left.iter_mut().chain(rows.iter_mut().flatten()).for_each(f);
            }
            ExprNode::Call(_, args) => args.iter_mut().for_each(f),
            ExprNode::Dsl(call) => call.args.iter_mut().for_each(f),
            ExprNode::Aggregate(aggregate) => {
                if let Some(arg) = aggregate.arg.expr_mut() {
                    f(arg);
                }
            }
            ExprNode::Subquery(subquery) => {
                if let Some(tested) = subquery.kind_mut().tested_mut() {
                    f(tested);
                }
            }
        }
    }

    /// Whether this expression contains an aggregate outside a window.
    pub fn has_group_aggregate(&self) -> bool {
        match self {
            ExprNode::Aggregate(aggregate) if aggregate.window.is_none() => true,
            _ => self
                .try_children(|child| match child.has_group_aggregate() {
                    true => Err(()),
                    false => Ok(()),
                })
                .is_err(),
        }
    }
}

/// Refuses any aggregate in `node`, which stands in `clause`.
pub(super) fn no_aggregate(node: &ExprNode, clause: Clause) -> Result<(), SourceError> {
    match node {
        ExprNode::Aggregate(aggregate) => Err(SourceError::MisplacedAggregate {
            function: aggregate.function,
            clause,
        }),
        _ => node.try_children(|child| no_aggregate(child, clause)),
    }
}

/// Refuses an aggregate inside another, and a window aggregate unless
/// `windows`.
fn nested(node: &ExprNode, windows: bool, clause: Clause) -> Result<(), SourceError> {
    match node {
        ExprNode::Aggregate(aggregate) if aggregate.window.is_some() && !windows => {
            Err(SourceError::MisplacedAggregate {
                function: aggregate.function,
                clause,
            })
        }
        ExprNode::Aggregate(aggregate) => aggregate
            .arg
            .expr()
            .map_or(Ok(()), |arg| no_aggregate(arg, Clause::Aggregate)),
        _ => node.try_children(|child| nested(child, windows, clause)),
    }
}

impl Select {
    /// Whether this select yields a row per group rather than per row: it
    /// has `GROUP BY` keys, a `HAVING` condition, or an aggregate outside a
    /// window in its projection or ordering.
    pub fn is_grouped(&self) -> bool {
        !self.group_by.is_empty()
            || self.having.is_some()
            || self.projection.iter().any(ExprNode::has_group_aggregate)
            || self.order_by.iter().any(|o| o.expr.has_group_aggregate())
    }

    pub(super) fn check_grouping(&self) -> Result<(), SourceError> {
        if let FromClause::Join { joins, .. } = &self.from {
            for join in joins {
                no_aggregate(&join.on, Clause::JoinCondition)?;
            }
        }

        if let Some(filter) = &self.filter {
            no_aggregate(filter, Clause::Filter)?;
        }

        for key in &self.group_by {
            no_aggregate(key, Clause::GroupBy)?;
        }

        for paging in self.limit.iter().chain(&self.offset) {
            no_aggregate(paging, Clause::Paging)?;
        }

        if let Some(having) = &self.having {
            nested(having, false, Clause::Having)?;
        }

        for node in self
            .projection
            .iter()
            .chain(self.order_by.iter().map(|o| &o.expr))
        {
            nested(node, true, Clause::Aggregate)?;
        }

        if !self.is_grouped() {
            return Ok(());
        }

        self.projection
            .iter()
            .chain(&self.having)
            .chain(self.order_by.iter().map(|o| &o.expr))
            .try_for_each(|node| self.grouped(node))
    }

    /// Whether the keys hold every column of `source`'s primary key, so
    /// that each group has one row of that source's table and reads any of
    /// its columns: PostgreSQL's functional dependence on a primary key.
    fn keyed(&self, source: SourceId) -> bool {
        let Some(table) = self.from.source(source) else {
            return false;
        };

        !table.primary_key.is_empty()
            && table.primary_key.iter().all(|name| {
                self.group_by.iter().any(|key| {
                    matches!(key, ExprNode::Column(column) if column.depth == 0 && column.source == source && column.name == *name)
                })
            })
    }

    /// The columns `HAVING` reads outside its aggregates and grouping
    /// keys: those a grouped primary key determines. MySQL resolves a
    /// `HAVING` column outside an aggregate against the select list and the
    /// keys only, so it reads these as `MIN(..)`: every row of the group
    /// holds the same value of each.
    pub fn determined_in_having(&self) -> Vec<ColumnRef> {
        let mut columns = Vec::new();

        if let Some(having) = &self.having {
            self.determined(having, &mut columns);
        }

        columns
    }

    fn determined(&self, node: &ExprNode, columns: &mut Vec<ColumnRef>) {
        if self.group_by.contains(node) {
            return;
        }

        match node {
            ExprNode::Column(column) | ExprNode::JsonPath { column, .. } if column.depth == 0 => {
                columns.push(*column);
            }
            ExprNode::Column(_) | ExprNode::JsonPath { .. } | ExprNode::Aggregate(_) => {}
            _ => {
                let _ = node.try_children(|child| {
                    self.determined(child, columns);
                    Ok::<(), ()>(())
                });
            }
        }
    }

    /// Refuses a column `node` reads outside an aggregate, a key, and a
    /// table whose primary key is grouped, a subquery's columns of this
    /// select included: a correlated subquery runs once per group. A
    /// column of a statement further out is one value for the whole
    /// select.
    fn grouped(&self, node: &ExprNode) -> Result<(), SourceError> {
        if self.group_by.contains(node) {
            return Ok(());
        }

        match node {
            ExprNode::Column(column) | ExprNode::JsonPath { column, .. }
                if column.depth > 0 || self.keyed(column.source) =>
            {
                Ok(())
            }
            ExprNode::Column(column) | ExprNode::JsonPath { column, .. } => {
                Err(SourceError::UngroupedColumn {
                    column: column.name,
                    row_source: column.source,
                })
            }
            ExprNode::Aggregate(aggregate) if aggregate.window.is_none() => Ok(()),
            ExprNode::Subquery(subquery) => {
                if let Some(tested) = subquery.kind().tested() {
                    self.grouped(tested)?;
                }

                subquery.query().try_exprs(|inner| {
                    nested_columns(inner, 1, &mut |column, level| match column.depth == level {
                        true => self.grouped(&ExprNode::Column(ColumnRef { depth: 0, ..column })),
                        false => Ok(()),
                    })
                })
            }
            ExprNode::Aggregate(aggregate) => match &aggregate.arg {
                AggregateArg::Rows => Ok(()),
                AggregateArg::Value(arg) | AggregateArg::Distinct(arg) => self.grouped(arg),
            },
            _ => node.try_children(|child| self.grouped(child)),
        }
    }
}

/// Refuses any aggregate in a write's expressions.
pub(super) fn no_aggregate_in_write<'a>(
    nodes: impl IntoIterator<Item = &'a ExprNode>,
) -> Result<(), SourceError> {
    nodes
        .into_iter()
        .try_for_each(|node| no_aggregate(node, Clause::Write))
}

#[cfg(test)]
mod tests;
