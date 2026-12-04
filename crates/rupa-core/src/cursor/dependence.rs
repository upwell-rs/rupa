//! What a cursor's sort keys fix of a joined row, through functional
//! dependence: a source whose unique key the keys hold is fixed, and so is
//! one whose unique key a join condition equates with fixed values, such as
//! the parent an `INNER JOIN` reaches along a child's foreign key.
//!
//! "Fixed" is about two rows of the query whose sort keys are equal: they
//! hold the same row of a fixed source (or both hold its `NULL`s, where a
//! left join found none), and the same value in a fixed column.

#[cfg(test)]
mod tests;

use super::SourceKeys;
use crate::ir::{BinOp, ColumnRef, ExprNode, FromClause, Join, JoinKind, SourceId};

/// The sources and columns that sort keys fix over the rows of a select,
/// closed under the join conditions.
pub(super) struct Fixed<'a> {
    from: &'a FromClause,
    sources: &'a [SourceKeys],
    rows: Vec<bool>,
    columns: Vec<Pinned>,
}

/// A fixed column of a source not fixed itself.
#[derive(Debug, Clone, Copy)]
struct Pinned {
    source: SourceId,
    name: &'static str,
    /// Never `NULL` in any row: an inner join's equality holds in every
    /// row, which `NULL` never satisfies.
    non_null: bool,
}

impl<'a> Fixed<'a> {
    /// What sort keys `keys`, columns of `from`'s sources described by
    /// `sources`, fix.
    pub(super) fn new<'k>(
        from: &'a FromClause,
        sources: &'a [SourceKeys],
        keys: impl Iterator<Item = &'k ColumnRef>,
    ) -> Self {
        let mut fixed = Self {
            from,
            sources,
            rows: vec![false; from.source_count()],
            columns: keys
                .map(|key| Pinned {
                    source: key.source,
                    name: key.name,
                    non_null: false,
                })
                .collect(),
        };

        fixed.settle();

        fixed
    }

    /// Whether every source is fixed: the sort keys tell any two rows apart.
    pub(super) fn every_source(&self) -> bool {
        self.rows.iter().all(|fixed| *fixed)
    }

    /// Whether `column` is fixed.
    pub(super) fn column(&self, column: &ColumnRef) -> bool {
        self.pinned(column.source, column.name).is_some()
    }

    /// Fixes what follows from what is fixed, until nothing more does.
    fn settle(&mut self) {
        let from = self.from;
        let joins = match from {
            FromClause::Table(_) => &[][..],
            FromClause::Join { joins, .. } => &joins[..],
        };

        loop {
            let mut changed = false;

            for join in joins.iter().filter(|join| join.kind == JoinKind::Inner) {
                for_each_equality(&join.on, &mut |l, r| {
                    changed |= self.pin(l, r) | self.pin(r, l);
                });
            }

            for n in 0..self.rows.len() {
                if !self.rows[n] && self.determined(n) {
                    self.rows[n] = true;
                    changed = true;
                }
            }

            if !changed {
                return;
            }
        }
    }

    /// Fixes `column`, never `NULL`, when an inner join equates it with
    /// `to` and `to` is fixed; whether that is new.
    fn pin(&mut self, to: &ExprNode, column: &ExprNode) -> bool {
        let ExprNode::Column(column) = column else {
            return false;
        };
        let known = match self.pinned(column.source, column.name) {
            Some(Some(pinned)) => pinned.non_null,
            Some(None) => true,
            None => false,
        };

        if known || !self.value(to) {
            return false;
        }

        self.columns.push(Pinned {
            source: column.source,
            name: column.name,
            non_null: true,
        });

        true
    }

    /// Whether column `name` of `source` is fixed: `Some(None)` through
    /// its source, `Some(Some(pin))` on its own, the most informative pin.
    fn pinned(&self, source: SourceId, name: &str) -> Option<Option<Pinned>> {
        if self.row(source) {
            return Some(None);
        }

        self.columns
            .iter()
            .filter(|pinned| pinned.source == source && pinned.name == name)
            .max_by_key(|pinned| pinned.non_null)
            .map(|pinned| Some(*pinned))
    }

    /// Whether source `source` is fixed.
    fn row(&self, source: SourceId) -> bool {
        self.rows
            .get(usize::from(source.0))
            .copied()
            .unwrap_or(false)
    }

    /// Whether `expr` has one value in every row with the same sort keys:
    /// a bound value, or a fixed column.
    fn value(&self, expr: &ExprNode) -> bool {
        match expr {
            ExprNode::Param(_) => true,
            ExprNode::Column(column) => self.column(column),
            _ => false,
        }
    }

    /// Whether source `n` is fixed by what is: its unique key is fixed, or
    /// it is left-joined and [matched once](Self::matched_once).
    fn determined(&self, n: usize) -> bool {
        self.keyed(n, &[])
            || self
                .left_join(n)
                .is_some_and(|join| self.matched_once(n, &join.on))
    }

    /// Whether the fixed columns, and `equated` (columns of source `n`
    /// never `NULL` where it has a row), hold a unique key of source `n`:
    /// its primary key, or a declared unique key whose columns are each
    /// `NOT NULL`, equated, or pinned never `NULL`.
    fn keyed(&self, n: usize, equated: &[&str]) -> bool {
        let Some(keys) = self.sources.get(n) else {
            return false;
        };
        let source = SourceId(n as u16);
        let fixed = |name: &&str| equated.contains(name) || self.pinned(source, name).is_some();
        let never_null = |name: &&str| {
            let declared = keys
                .columns
                .iter()
                .any(|meta| meta.name == *name && !meta.nullable);
            let pinned = matches!(
                self.pinned(source, name),
                Some(Some(Pinned { non_null: true, .. }))
            );

            declared || pinned || equated.contains(name)
        };

        (!keys.id.is_empty() && keys.id.iter().all(fixed))
            || keys.unique.unwrap_or_default().iter().any(|key| {
                key.columns
                    .iter()
                    .all(|name| fixed(name) && never_null(name))
            })
    }

    /// Whether left-joined source `n`, joined `on`, matches at most one
    /// row, the same in every row with the same sort keys: `on` reads only
    /// fixed columns of the other sources, so whether a row matches is
    /// fixed, and a unique key of `n` is fixed once the columns `on`
    /// equates with fixed values count. Where nothing matches, its `NULL`s
    /// are the same too.
    fn matched_once(&self, n: usize, on: &ExprNode) -> bool {
        let source = SourceId(n as u16);
        let reads_fixed = reads_only(on, &mut |column| {
            column.source == source || self.column(column)
        });
        let mut equated = Vec::new();

        if !reads_fixed {
            return false;
        }

        for_each_equality(on, &mut |l, r| {
            for (column, to) in [(l, r), (r, l)] {
                if let ExprNode::Column(column) = column
                    && column.source == source
                    && !matches!(to, ExprNode::Column(c) if c.source == source)
                    && self.value(to)
                {
                    equated.push(column.name);
                }
            }
        });

        self.keyed(n, &equated)
    }

    /// The join that left-joins source `n`, if it is one.
    fn left_join(&self, n: usize) -> Option<&'a Join> {
        let FromClause::Join { joins, .. } = self.from else {
            return None;
        };

        n.checked_sub(1)
            .and_then(|n| joins.get(n))
            .filter(|join| join.kind == JoinKind::Left)
    }
}

/// Calls `f` with both sides of each equality `condition` requires: its
/// `=` comparisons, through `AND` and row comparisons.
fn for_each_equality(condition: &ExprNode, f: &mut impl FnMut(&ExprNode, &ExprNode)) {
    match condition {
        ExprNode::Binary(BinOp::And, l, r) => {
            for_each_equality(l, f);
            for_each_equality(r, f);
        }
        ExprNode::Binary(BinOp::Eq, l, r) => f(l, r),
        ExprNode::RowCompare {
            op: BinOp::Eq,
            left,
            right,
        } if left.len() == right.len() => {
            for (l, r) in left.iter().zip(right) {
                f(l, r);
            }
        }
        _ => {}
    }
}

/// Whether every column `expr` reads is `allowed`.
fn reads_only(expr: &ExprNode, allowed: &mut impl FnMut(&ColumnRef) -> bool) -> bool {
    match expr {
        ExprNode::Column(column) | ExprNode::JsonPath { column, .. } => allowed(column),
        _ => expr
            .try_children(|child| match reads_only(child, allowed) {
                true => Ok(()),
                false => Err(()),
            })
            .is_ok(),
    }
}
