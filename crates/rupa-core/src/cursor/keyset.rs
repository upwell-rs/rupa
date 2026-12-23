//! [`Keyset`], the sort keys of a paged query.

use super::codec;
use super::dependence::{fixed_by, source_column};
use super::key::{Key, aggregate_key, and, or, shape, source_key};
use super::{Cursor, CursorError, Position, SourceKeys};
use crate::entity::Relation;
use crate::error::{ResultError, RowError};
use crate::ir::{BinOp, ColumnRef, Direction, ExprNode, Select};
use crate::row::Row;
use crate::value::Value;

/// What decoding a [`CursorPage`] needs from its query: the sort keys, the
/// page size and the fingerprint its cursors carry. Built by
/// [`SelectBuilder::cursor_page`](crate::builder::SelectBuilder::cursor_page);
/// not public API.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq)]
pub struct Keyset {
    keys: Vec<Key>,
    pub(super) limit: Option<usize>,
    pub(super) fingerprint: u64,
    /// Whether a key reads an aggregate, so the condition on a position
    /// goes in `HAVING`.
    aggregates: bool,
}

/// The columns among `keys`.
fn columns(keys: &[Key]) -> impl Iterator<Item = &ColumnRef> + Clone {
    keys.iter().filter_map(|key| match &key.expr {
        ExprNode::Column(column) => Some(column),
        _ => None,
    })
}

impl Keyset {
    /// The sort keys of `select`, over the columns of `R`.
    pub(crate) fn of<R: Relation>(select: &mut Select) -> Result<Self, CursorError> {
        Self::of_sources(select, &[SourceKeys::of::<R>()])
    }

    /// The sort keys of `select`, a select or join whose source `n` has the
    /// columns and keys `sources[n]`: columns of the sources that fix a
    /// unique key of each, held or reached through a join condition. A key
    /// the projection lacks (a column the model doesn't read) is selected
    /// after it, where the rows' decoding doesn't look.
    ///
    /// Over groups (a model's grouped select) they fix every grouping key
    /// instead, and may be aggregates the projection reads; the condition
    /// on a position then goes in `HAVING`.
    pub(crate) fn of_sources(
        select: &mut Select,
        sources: &[SourceKeys],
    ) -> Result<Self, CursorError> {
        let mut keys = Vec::with_capacity(select.order_by.len());
        let mut hash = shape(&select.from);
        let grouped = select.is_grouped();

        if grouped {
            hash.write(&[2]);
        }

        for (position, order) in select.order_by.iter().enumerate() {
            let (key, name) = match &order.expr {
                ExprNode::Column(column) => {
                    let (projection, from) = (&mut select.projection, &select.from);

                    source_key(projection, from, sources, column, position, &mut hash)?
                }
                ExprNode::Aggregate(aggregate) if grouped && aggregate.window.is_none() => {
                    aggregate_key(&select.projection, aggregate, position, &mut hash)?
                }
                _ => return Err(CursorError::NotAColumn { position }),
            };

            hash.write(&[0]);
            hash.write(name.as_bytes());
            hash.write(&[key.code, order.direction as u8]);
            keys.push(Key {
                expr: order.expr.clone(),
                name,
                position: key.position,
                ty: key.ty,
                nullable: key.nullable,
                direction: order.direction,
            });
        }

        let unique = fixed_by(
            &select.from,
            sources,
            columns(&keys),
            |fixed| match grouped {
                true => select.group_by.iter().all(|group| {
                    keys.iter().any(|k| k.expr == *group)
                        || matches!(group, ExprNode::Column(c) if fixed.column(&source_column(c)))
                }),
                false => fixed.every_source(),
            },
        );

        if !unique {
            return Err(CursorError::NotUnique);
        }

        Ok(Self {
            aggregates: keys.iter().any(|k| k.expr.has_group_aggregate()),
            keys,
            limit: None,
            fingerprint: hash.finish(),
        })
    }

    /// Whether the condition on a position reads an aggregate, and goes in
    /// `HAVING` rather than `WHERE`.
    pub(crate) fn reads_aggregates(&self) -> bool {
        self.aggregates
    }

    /// Pages of at most `limit` rows.
    pub(crate) fn limited(mut self, limit: Option<usize>) -> Self {
        self.limit = limit;
        self
    }

    /// The condition that keeps the rows after `position`, checked to be a
    /// position of this query.
    pub(crate) fn after(&self, position: Position) -> Result<ExprNode, CursorError> {
        let Position {
            fingerprint,
            values,
        } = position;

        if fingerprint != self.fingerprint {
            return Err(CursorError::OtherQuery);
        }

        if values.len() != self.keys.len() {
            return Err(CursorError::KeyCount {
                expected: self.keys.len(),
                found: values.len(),
            });
        }

        for (key, value) in self.keys.iter().zip(&values) {
            match value {
                Value::Null(_) if !key.nullable => {
                    return Err(CursorError::UnexpectedNull { column: key.name });
                }
                Value::Null(_) => {}
                value if value.sql_type() != key.ty => {
                    return Err(CursorError::KeyType {
                        column: key.name,
                        expected: key.ty,
                        found: value.sql_type(),
                    });
                }
                _ => {}
            }
        }

        Ok(self.condition(values))
    }

    /// Rows after the position `values`: a row-value comparison when
    /// every key sorts the same way and none is nullable, otherwise
    /// `k1 after v1 OR (k1 = v1 AND k2 after v2) OR ..`.
    fn condition(&self, values: Vec<Value>) -> ExprNode {
        let direction = self.keys.first().map(|k| k.direction);
        let row = self.keys.len() > 1
            && self
                .keys
                .iter()
                .all(|k| !k.nullable && Some(k.direction) == direction);

        if row {
            return ExprNode::RowCompare {
                op: match direction {
                    Some(Direction::Desc) => BinOp::Lt,
                    _ => BinOp::Gt,
                },
                left: self.keys.iter().map(|k| k.expr.clone()).collect(),
                right: values.into_iter().map(ExprNode::Value).collect(),
            };
        }

        let mut any: Option<ExprNode> = None;
        let mut ties: Option<ExprNode> = None;
        let last = self.keys.len().saturating_sub(1);

        for (n, (key, value)) in self.keys.iter().zip(values).enumerate() {
            let tie = (n < last).then(|| key.tie(value.clone()));

            if let Some(after) = key.after(value) {
                let disjunct = match &ties {
                    Some(ties) => and(ties.clone(), after),
                    None => after,
                };

                any = Some(match any {
                    Some(any) => or(any, disjunct),
                    None => disjunct,
                });
            }

            if let Some(tie) = tie {
                ties = Some(match ties {
                    Some(ties) => and(ties, tie),
                    None => tie,
                });
            }
        }

        any.unwrap_or(ExprNode::Value(Value::Bool(false)))
    }

    /// The cursor of `row`, the last of a full page.
    pub(super) fn cursor(&self, row: &dyn Row) -> Result<Cursor, ResultError> {
        let values = self
            .keys
            .iter()
            .map(|k| row.get(k.position, k.ty))
            .collect::<Result<Vec<_>, RowError>>()?;

        Ok(Cursor(codec::encode(self.fingerprint, &values)?))
    }
}
