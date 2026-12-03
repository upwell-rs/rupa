//! Keyset pagination: pages that continue after the last row of the
//! previous one, whatever was inserted or deleted before it.
//!
//! ```ignore
//! let first = select::<Book>()
//!     .order_by(Book::YEAR.desc())
//!     .order_by(Book::ID.asc())
//!     .limit(20)
//!     .cursor_page()
//!     .execute(&db)?;
//! let second = select::<Book>()
//!     .order_by(Book::YEAR.desc())
//!     .order_by(Book::ID.asc())
//!     .after(first.next.as_ref())
//!     .limit(20)
//!     .cursor_page()
//!     .execute(&db)?;
//! ```
//!
//! The sort keys must be columns of the entity and must end in a unique
//! key: every column of the primary key, or of a declared unique key whose
//! columns are all `NOT NULL`. Otherwise two rows could tie and a page
//! boundary could skip or repeat one. `#[query]` checks this at compile
//! time; the builder refuses the query with [`CursorError::NotUnique`].
//!
//! A [`Cursor`] is opaque text that holds the last row's key values and a
//! fingerprint of the table and sort keys. The values are always bound as
//! parameters. A cursor of another query or sort order is refused with
//! [`CursorError::OtherQuery`], and an altered one with
//! [`CursorError::Malformed`]. A cursor is not signed: it is a position,
//! and anyone may write one for any position.
//!
//! The query fetches one row more than the limit, to know whether there
//! is a next page. `NULL`s sort as in PostgreSQL on every backend: last
//! ascending, first descending.

mod codec;
#[cfg(test)]
mod tests;

use std::fmt;
use std::str::FromStr;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::column::{ColumnMeta, StorageKind};
use crate::entity::{FromRow, Relation, UniqueKey};
use crate::error::{ResultError, RowError};
use crate::ir::{BinOp, ColumnRef, Direction, ExprNode, Select, UnOp};
use crate::query::{Output, Query, QueryResult};
use crate::row::{Row, RowCursor};
use crate::value::{SqlType, Value};

use codec::{Fnv, type_code};

/// A position in a keyset-paginated query: where the next page starts.
///
/// Opaque, URL-safe text. Send it to the client as it is
/// ([`as_str`](Self::as_str), `Display`, serde) and read it back with
/// [`FromStr`] or serde; the query that takes it checks that it is its
/// own.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Cursor(String);

impl Cursor {
    /// The cursor's text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The position the cursor holds, checked to be well formed.
    pub(crate) fn position(&self) -> Result<Position, CursorError> {
        let (fingerprint, values) = codec::decode(&self.0)?;

        Ok(Position {
            fingerprint,
            values,
        })
    }
}

/// A decoded cursor: the fingerprint of its query and its key values.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Position {
    fingerprint: u64,
    values: Vec<Value>,
}

impl fmt::Debug for Cursor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Cursor").field(&self.0).finish()
    }
}

impl fmt::Display for Cursor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Reads cursor text, refusing text no cursor has.
impl FromStr for Cursor {
    type Err = CursorError;

    fn from_str(text: &str) -> Result<Self, CursorError> {
        codec::decode(text)?;

        Ok(Self(text.to_owned()))
    }
}

impl Serialize for Cursor {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Cursor {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;

        codec::decode(&text).map_err(D::Error::custom)?;

        Ok(Self(text))
    }
}

/// Why a cursor, or a query paginated by one, was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum CursorError {
    /// The text is not a cursor, or it was altered.
    #[error("the cursor is malformed or was altered")]
    Malformed,
    /// The cursor was written by an incompatible version of rupa.
    #[error("the cursor has an unknown version ({0})")]
    Version(u8),
    /// The cursor belongs to another table or sort order.
    #[error("the cursor belongs to another query or sort order")]
    OtherQuery,
    /// The cursor holds another number of values than the query has sort
    /// keys.
    #[error("the cursor holds {found} values for {expected} sort keys")]
    KeyCount {
        /// The query's sort keys.
        expected: usize,
        /// The cursor's values.
        found: usize,
    },
    /// A value of the cursor has another type than its sort key.
    #[error("the cursor's value for `{column}` is {found:?}, not {expected:?}")]
    KeyType {
        /// The sort key's column.
        column: &'static str,
        /// The column's type.
        expected: SqlType,
        /// The value's type.
        found: SqlType,
    },
    /// The cursor holds `NULL` for a column that cannot be `NULL`.
    #[error("the cursor holds NULL for `{column}`, which is NOT NULL")]
    UnexpectedNull {
        /// The sort key's column.
        column: &'static str,
    },
    /// A sort key is not a column of the entity.
    #[error("sort key {position} is not a column of the entity; a cursor reads columns only")]
    NotAColumn {
        /// The key's position among the sort keys, from 0.
        position: usize,
    },
    /// A sort key is a JSON column, which has no order every backend
    /// shares.
    #[error("a JSON column cannot be a cursor's sort key")]
    JsonKey,
    /// The sort keys do not end in a unique key, so a page boundary could
    /// fall between two rows that tie.
    #[error(
        "a cursor needs sort keys that hold the primary key or a unique key of NOT NULL columns"
    )]
    NotUnique,
    /// More than 255 sort keys, or a value over 4 GiB.
    #[error("the cursor would be too large")]
    TooManyKeys,
}

/// One page of a keyset-paginated query: its rows, and the cursor of the
/// next page when there is one.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq)]
pub struct CursorPage<T> {
    /// The page's rows, in order.
    pub items: Vec<T>,
    /// Where the next page starts; `None` on the last page.
    pub next: Option<Cursor>,
}

impl<T> CursorPage<T> {
    /// A page of `items`, followed by the page at `next` if any.
    pub fn new(items: Vec<T>, next: Option<Cursor>) -> Self {
        Self { items, next }
    }
}

/// A sort key, read from the rows by position.
#[derive(Debug, Clone, PartialEq)]
struct Key {
    column: ColumnRef,
    position: usize,
    ty: SqlType,
    nullable: bool,
    direction: Direction,
}

impl Key {
    /// Rows strictly after `value` on this key, with PostgreSQL's `NULL`
    /// order; `None` when there are none (after a `NULL` ascending).
    fn after(&self, value: Value) -> Option<ExprNode> {
        let column = || Box::new(ExprNode::Column(self.column));
        let is_null = |op| ExprNode::Unary(op, column());

        match (self.direction, value.is_null()) {
            (Direction::Asc, true) => None,
            (Direction::Desc, true) => Some(is_null(UnOp::IsNotNull)),
            (Direction::Asc, false) => {
                let greater =
                    ExprNode::Binary(BinOp::Gt, column(), Box::new(ExprNode::Param(value)));

                Some(if self.nullable {
                    or(greater, is_null(UnOp::IsNull))
                } else {
                    greater
                })
            }
            (Direction::Desc, false) => Some(ExprNode::Binary(
                BinOp::Lt,
                column(),
                Box::new(ExprNode::Param(value)),
            )),
        }
    }

    /// Rows that tie with `value` on this key.
    fn tie(&self, value: Value) -> ExprNode {
        let column = Box::new(ExprNode::Column(self.column));

        if value.is_null() {
            ExprNode::Unary(UnOp::IsNull, column)
        } else {
            ExprNode::Binary(BinOp::Eq, column, Box::new(ExprNode::Param(value)))
        }
    }
}

fn or(l: ExprNode, r: ExprNode) -> ExprNode {
    ExprNode::Binary(BinOp::Or, Box::new(l), Box::new(r))
}

fn and(l: ExprNode, r: ExprNode) -> ExprNode {
    ExprNode::Binary(BinOp::And, Box::new(l), Box::new(r))
}

/// What decoding a [`CursorPage`] needs from its query: the sort keys, the
/// page size and the fingerprint its cursors carry. Built by
/// [`SelectBuilder::cursor_page`](crate::builder::SelectBuilder::cursor_page);
/// not public API.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq)]
pub struct Keyset {
    keys: Vec<Key>,
    limit: Option<usize>,
    fingerprint: u64,
}

impl Keyset {
    /// The sort keys of `select`, over the columns of `R`.
    pub(crate) fn of<R: Relation>(select: &Select) -> Result<Self, CursorError> {
        let mut keys = Vec::with_capacity(select.order_by.len());
        let mut hash = Fnv::new();

        hash.write(R::TABLE.schema.unwrap_or_default().as_bytes());
        hash.write(&[0]);
        hash.write(R::TABLE.name.as_bytes());

        for (position, order) in select.order_by.iter().enumerate() {
            let ExprNode::Column(column) = &order.expr else {
                return Err(CursorError::NotAColumn { position });
            };
            let meta = R::COLUMNS
                .iter()
                .find(|c| c.name == column.name)
                .ok_or(CursorError::NotAColumn { position })?;
            let code = match meta.kind {
                StorageKind::Scalar => type_code(meta.sql_type),
                StorageKind::Json => None,
            }
            .ok_or(CursorError::JsonKey)?;
            let index = select
                .projection
                .iter()
                .position(|p| {
                    matches!(p, ExprNode::Column(c) if c.source == column.source && c.name == column.name)
                })
                .ok_or(CursorError::NotAColumn { position })?;

            hash.write(&[0]);
            hash.write(meta.name.as_bytes());
            hash.write(&[code, order.direction as u8]);
            keys.push(Key {
                column: *column,
                position: index,
                ty: meta.sql_type,
                nullable: meta.nullable,
                direction: order.direction,
            });
        }

        let names: Vec<&str> = keys.iter().map(|k| k.column.name).collect();

        if !unique_order(R::COLUMNS, R::ID_COLUMNS, R::UNIQUE_KEYS, &names, false) {
            return Err(CursorError::NotUnique);
        }

        Ok(Self {
            keys,
            limit: None,
            fingerprint: hash.finish(),
        })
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
                    return Err(CursorError::UnexpectedNull {
                        column: key.column.name,
                    });
                }
                Value::Null(_) => {}
                value if value.sql_type() != key.ty => {
                    return Err(CursorError::KeyType {
                        column: key.column.name,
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
                left: self
                    .keys
                    .iter()
                    .map(|k| ExprNode::Column(k.column))
                    .collect(),
                right: values.into_iter().map(ExprNode::Param).collect(),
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

        any.unwrap_or(ExprNode::Param(Value::Bool(false)))
    }

    /// The cursor of `row`, the last of a full page.
    fn cursor(&self, row: &dyn Row) -> Result<Cursor, ResultError> {
        let values = self
            .keys
            .iter()
            .map(|k| row.get(k.position, k.ty))
            .collect::<Result<Vec<_>, RowError>>()?;

        Ok(Cursor(codec::encode(self.fingerprint, &values)?))
    }
}

/// Whether sort keys `order` (column names, or field names when `fields`)
/// hold every column of the primary key, or of a unique key whose columns
/// are all `NOT NULL`. Used by generated code at compile time; not public
/// API.
#[doc(hidden)]
pub const fn unique_order(
    columns: &[ColumnMeta],
    id: &[&str],
    unique: Option<&[UniqueKey]>,
    order: &[&str],
    fields: bool,
) -> bool {
    if !id.is_empty() && holds_all(columns, id, order, fields, false) {
        return true;
    }

    let Some(unique) = unique else {
        return false;
    };
    let mut n = 0;

    while n < unique.len() {
        if holds_all(columns, unique[n].columns, order, fields, true) {
            return true;
        }

        n += 1;
    }

    false
}

/// Whether `order` holds every column of `key`, each `NOT NULL` when
/// `not_null`.
const fn holds_all(
    columns: &[ColumnMeta],
    key: &[&str],
    order: &[&str],
    fields: bool,
    not_null: bool,
) -> bool {
    let mut k = 0;

    while k < key.len() {
        let mut found = false;
        let mut o = 0;

        while o < order.len() && !found {
            let mut c = 0;

            while c < columns.len() && !found {
                let meta = &columns[c];
                let named = if fields { meta.field } else { meta.name };

                found = same(named, order[o])
                    && same(meta.name, key[k])
                    && !(not_null && meta.nullable);
                c += 1;
            }

            o += 1;
        }

        if !found {
            return false;
        }

        k += 1;
    }

    true
}

const fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());

    if a.len() != b.len() {
        return false;
    }

    let mut i = 0;

    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }

        i += 1;
    }

    true
}

impl<T: FromRow> QueryResult for CursorPage<T> {
    /// A page needs its query's sort keys: run it with `execute`.
    fn from_output(_: Output<'_>) -> Result<Self, ResultError> {
        Err(ResultError::ShapeMismatch)
    }

    fn from_output_in(output: Output<'_>, query: &Query<Self>) -> Result<Self, ResultError> {
        let Some(keyset) = query.keyset() else {
            return Self::from_output(output);
        };
        let Output::Rows(rows) = output else {
            return Err(ResultError::ShapeMismatch);
        };

        page(rows, keyset)
    }
}

fn page<T: FromRow>(
    rows: &mut dyn RowCursor<Error = RowError>,
    keyset: &Keyset,
) -> Result<CursorPage<T>, ResultError> {
    let mut items = Vec::new();
    let mut last = None;

    while let Some(row) = rows.next_row() {
        let row = row?;

        if keyset.limit.is_some_and(|limit| items.len() == limit) {
            return Ok(CursorPage::new(items, last));
        }

        if keyset.limit == Some(items.len() + 1) {
            last = Some(keyset.cursor(row)?);
        }

        items.push(T::from_row(row)?);
    }

    Ok(CursorPage::new(items, None))
}
