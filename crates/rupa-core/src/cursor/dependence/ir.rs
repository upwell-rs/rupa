//! The cursor check of a query built at run time: its IR read as join
//! shapes.

use super::fixed::{Fixed, FixedColumn};
use super::shape::{JoinShape, Side, SourceColumn};
use crate::cursor::SourceKeys;
use crate::ir::{BinOp, ColumnRef, ExprNode, FromClause, JoinKind};

/// Runs `answer` on what sort keys `keys` fix over `from`, whose source
/// `n` has the columns and keys `sources[n]`.
pub(crate) fn fixed_by<'k, R>(
    from: &FromClause,
    sources: &[SourceKeys],
    keys: impl Iterator<Item = &'k ColumnRef> + Clone,
    answer: impl FnOnce(&Fixed<'_, '_>) -> R,
) -> R {
    let joins = match from {
        FromClause::Table(_) => &[][..],
        FromClause::Join { joins, .. } => &joins[..],
    };
    let conditions: Vec<_> = joins
        .iter()
        .map(|join| (equalities(&join.on), reads(&join.on)))
        .collect();
    let shapes: Vec<_> = joins
        .iter()
        .zip(&conditions)
        .map(|(join, (equalities, reads))| {
            JoinShape::condition(join.kind == JoinKind::Left, equalities, reads)
        })
        .collect();
    let width = keys.clone().count()
        + 2 * conditions
            .iter()
            .map(|(equalities, _)| equalities.len())
            .sum::<usize>();
    let mut rows = vec![false; from.source_count()];
    let mut pins = vec![FixedColumn::EMPTY; width];
    let mut fixed = Fixed::new(sources, &shapes, &mut rows, &mut pins);

    for key in keys {
        fixed.seed(source_column(key));
    }

    fixed.settle();
    debug_assert!(fixed.complete(), "a slot for every source and fixed column");

    answer(&fixed)
}

/// `column` as the analysis names it.
pub(crate) fn source_column(column: &ColumnRef) -> SourceColumn<'static> {
    SourceColumn::new(column.source.0, column.name)
}

/// The equalities `condition` requires: its `=` comparisons, through
/// `AND` and row comparisons.
fn equalities(condition: &ExprNode) -> Vec<(Side<'static>, Side<'static>)> {
    fn walk(condition: &ExprNode, out: &mut Vec<(Side<'static>, Side<'static>)>) {
        match condition {
            ExprNode::Binary(BinOp::And, l, r) => {
                walk(l, out);
                walk(r, out);
            }
            ExprNode::Binary(BinOp::Eq, l, r) => out.push((side(l), side(r))),
            ExprNode::RowCompare {
                op: BinOp::Eq,
                left,
                right,
            } if left.len() == right.len() => {
                out.extend(left.iter().zip(right).map(|(l, r)| (side(l), side(r))));
            }
            _ => {}
        }
    }

    let mut out = Vec::new();

    walk(condition, &mut out);

    out
}

/// One side of an equality of the IR.
fn side(expr: &ExprNode) -> Side<'static> {
    match expr {
        ExprNode::OfType(inner, _) => side(inner),
        ExprNode::Column(column) => Side::Column(source_column(column)),
        ExprNode::Param(_) | ExprNode::Value(_) | ExprNode::Const(_) => Side::Value,
        _ => Side::Other,
    }
}

/// Every column `expr` reads, JSON paths' included.
fn reads(expr: &ExprNode) -> Vec<SourceColumn<'static>> {
    fn walk(expr: &ExprNode, out: &mut Vec<SourceColumn<'static>>) {
        match expr {
            ExprNode::Column(column) | ExprNode::JsonPath { column, .. } => {
                out.push(source_column(column));
            }
            _ => {
                let _ = expr.try_children(|child| {
                    walk(child, out);

                    Ok::<(), ()>(())
                });
            }
        }
    }

    let mut out = Vec::new();

    walk(expr, &mut out);

    out
}
