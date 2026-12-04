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
//! The sort keys must be columns of the entity and must hold a unique
//! key: every column of the primary key, or of a declared unique key whose
//! columns are all `NOT NULL`. Otherwise two rows could tie and a page
//! boundary could skip or repeat one. `#[query]` checks this at compile
//! time, over joins and groups as well; the builders refuse the query with
//! [`CursorError::NotUnique`] when it is built, before it runs. What
//! compile time cannot see (a join condition through a `$param` filter, an
//! entity spelled differently from its join, a hand-written row type) is
//! left to that check, which runs for `#[query]` too.
//!
//! A join pages the same way, its sort keys being columns of any of its
//! sources. A joined row is one row of each source (or `NULL`s where a left
//! join found none), so the keys must fix the row of every source: hold a
//! unique key of it, or reach it through a join condition. A join that
//! equates a source's primary key, or one of its unique keys, with fixed
//! values matches at most one of its rows, so that source needs no key of
//! its own (functional dependence). That is the parent a child's foreign
//! key references:
//!
//! ```ignore
//! select::<Review>()
//!     .join::<Item>()
//!     .inner()
//!     .order_by(|(review, _)| review.col(Review::ID).asc())
//!     .limit(20)
//!     .cursor_page()
//! ```
//!
//! - It holds for an `INNER JOIN` and for a `LEFT JOIN` alike: a left join
//!   adds one row of `NULL`s where nothing matches, never a second row.
//!   A left join's condition must read only fixed columns of the other
//!   sources, so whether it matches is fixed too.
//! - It follows chains: a chapter's key fixes its book, which fixes the
//!   book's author.
//! - It never goes from parent to children: an item's key leaves its
//!   reviews open, so `Item ⋈ Review` sorted by the item's key alone is
//!   refused. The item's key with a key of the review within its item
//!   (a unique `(item_id, n)`) is enough.
//! - An inner join equating a nullable unique key counts too, since `NULL`
//!   never equals anything.
//!
//! Groups of a `#[derive(Aggregate)]` struct sort by its fields, which must
//! fix every grouping key: hold it, or a key that determines it the same
//! way (a grouped primary key, or a joined parent's reference). They may
//! sort by aggregates too: the condition on the position then goes in
//! `HAVING`.
//!
//! A [`Cursor`] is opaque text that holds the last row's key values and a
//! fingerprint of the tables, joins and sort keys. The values are always
//! bound as parameters. A cursor of another query or sort order is refused
//! with [`CursorError::OtherQuery`], and an altered one with
//! [`CursorError::Malformed`]. A cursor is not signed: it is a position,
//! and anyone may write one for any position.
//!
//! The query fetches one row more than the limit, to know whether there
//! is a next page. `NULL`s sort as in PostgreSQL on every backend: last
//! ascending, first descending.

mod codec;
mod dependence;
#[cfg(test)]
mod tests;

use std::fmt;
use std::str::FromStr;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::column::{Column, ColumnMeta, KindMarker, StorageKind};
use crate::entity::{Entity, FromRow, KeyReference, Relation, UniqueKey};
use crate::error::{ResultError, RowError};
use crate::ir::{
    Aggregate, AggregateFn, BinOp, ColumnRef, Direction, ExprNode, FromClause, JoinKind, Select,
    SourceId, TableRef, UnOp,
};
use crate::query::{Output, Query, QueryResult};
use crate::row::{Row, RowCursor};
use crate::value::{ScalarColumn, SqlType, Value};

use codec::{Fnv, type_code};
use dependence::{fixed_by, same, source_column};

pub use dependence::{
    FixedColumn, GroupField, GroupKey, JoinShape, RelationEdge, RelationKey, RowKind, Side,
    SourceColumn, cursor_unique, fixed_width,
};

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
    /// A sort key is not a column of the entity or a join's sources, or,
    /// over groups, not a field of the `#[derive(Aggregate)]` struct.
    #[error(
        "sort key {position} is not a column of the rows, or a field of the groups; a cursor reads those only"
    )]
    NotAColumn {
        /// The key's position among the sort keys, from 0.
        position: usize,
    },
    /// A sort key is a JSON column, which has no order every backend
    /// shares.
    #[error("a JSON column cannot be a cursor's sort key")]
    JsonKey,
    /// The sort keys do not fix a unique key of every source (by holding
    /// it, or through a join condition) or, over groups, every grouping
    /// key, so a page boundary could fall between two rows that tie.
    #[error(
        "a cursor needs sort keys that hold the primary key or a unique key of NOT NULL columns of every source, or reach it through a join on that key; over groups, every grouping key"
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
    /// The column, or over groups the field's expression. Cloned into each
    /// condition on a position: an aggregate's is boxed, a column's isn't.
    expr: ExprNode,
    /// The column's or field's name, for messages.
    name: &'static str,
    position: usize,
    ty: SqlType,
    nullable: bool,
    direction: Direction,
}

impl Key {
    /// Rows strictly after `value` on this key, with PostgreSQL's `NULL`
    /// order; `None` when there are none (after a `NULL` ascending).
    fn after(&self, value: Value) -> Option<ExprNode> {
        let column = || Box::new(self.expr.clone());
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
        let column = Box::new(self.expr.clone());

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
    /// Whether a key reads an aggregate, so the condition on a position
    /// goes in `HAVING`.
    aggregates: bool,
}

/// What a cursor reads of one source's table: its columns and unique
/// keys. Generated code's; not public API.
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub struct SourceKeys {
    table: TableRef,
    columns: &'static [ColumnMeta],
    id: &'static [&'static str],
    unique: Option<&'static [UniqueKey]>,
    references: &'static [KeyReference],
}

impl SourceKeys {
    /// The columns and keys of `R`.
    pub const fn of<R: Relation>() -> Self {
        Self {
            table: R::TABLE,
            columns: R::COLUMNS,
            id: R::ID_COLUMNS,
            unique: R::UNIQUE_KEYS,
            references: R::KEY_REFERENCES,
        }
    }

    /// Whether sort keys `fields`, field names, hold a unique key of the
    /// table.
    pub const fn unique_fields(&self, fields: &[&str]) -> bool {
        unique_order(self.columns, self.id, self.unique, fields, true)
    }
}

/// The rows a `#[query]` cursor page reads, checked at compile time: an
/// entity's sort keys must hold one of its unique keys
/// ([`SourceKeys::unique_fields`]); a struct's are checked by
/// [`cursor_unique`], as its [`FromRow::ROW_KIND`] describes it.
/// Generated code's; not public API.
#[doc(hidden)]
pub trait CursorRows {
    /// The entity's keys; `None` for a struct.
    const KEYS: Option<SourceKeys>;
}

impl<E: Entity> CursorRows for E {
    const KEYS: Option<SourceKeys> = Some(SourceKeys::of::<E>());
}

/// What a cursor reads of a field of a `#[derive(Aggregate)]` struct: its
/// type, and whether it may be `NULL`. Generated code's; not public API.
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub struct FieldKey {
    ty: SqlType,
    json: bool,
    nullable: bool,
}

impl FieldKey {
    /// A field read from `column`: a grouping key, or a column a grouped
    /// primary key determines; `nullable` when the field is an `Option`.
    pub const fn column<E, T, K: KindMarker>(column: &Column<E, T, K>, nullable: bool) -> Self {
        Self {
            ty: column.sql_type(),
            json: matches!(K::KIND, StorageKind::Json),
            nullable,
        }
    }

    /// A field of scalar type `T`: an aggregate.
    pub const fn scalar<T: ScalarColumn>() -> Self {
        Self {
            ty: T::SQL_TYPE,
            json: false,
            nullable: T::NULLABLE,
        }
    }
}

/// The columns among `keys`.
fn columns(keys: &[Key]) -> impl Iterator<Item = &ColumnRef> + Clone {
    keys.iter().filter_map(|key| match &key.expr {
        ExprNode::Column(column) => Some(column),
        _ => None,
    })
}

/// Where a sort key is read and how: its projection index, type, type code
/// and nullability.
struct KeySpot {
    position: usize,
    ty: SqlType,
    code: u8,
    nullable: bool,
}

/// The sort key `column`, at `position`, of a source's columns; projected
/// after the rest when the projection lacks it.
fn source_key(
    projection: &mut Vec<ExprNode>,
    from: &FromClause,
    sources: &[SourceKeys],
    column: &ColumnRef,
    position: usize,
    hash: &mut Fnv,
) -> Result<(KeySpot, &'static str), CursorError> {
    let meta = sources
        .get(usize::from(column.source.0))
        .and_then(|source| source.columns.iter().find(|c| c.name == column.name))
        .ok_or(CursorError::NotAColumn { position })?;
    let code = match meta.kind {
        StorageKind::Scalar => type_code(meta.sql_type),
        StorageKind::Json => None,
    }
    .ok_or(CursorError::JsonKey)?;
    let projected = projection.iter().position(
        |p| matches!(p, ExprNode::Column(c) if c.source == column.source && c.name == column.name),
    );
    let index = match projected {
        Some(index) => index,
        None => {
            projection.push(ExprNode::Column(*column));
            projection.len() - 1
        }
    };

    if matches!(from, FromClause::Join { .. }) {
        hash.write(&column.source.0.to_le_bytes());
    }

    let spot = KeySpot {
        position: index,
        ty: meta.sql_type,
        code,
        nullable: meta.nullable || outer(from, column.source),
    };

    Ok((spot, meta.name))
}

/// The sort key `aggregate`, at `position`, of a grouped select: one its
/// projection reads. Named by its function; its argument's column goes in
/// the hash.
fn aggregate_key(
    projection: &[ExprNode],
    aggregate: &Aggregate,
    position: usize,
    hash: &mut Fnv,
) -> Result<(KeySpot, &'static str), CursorError> {
    let index = projection
        .iter()
        .position(|p| matches!(p, ExprNode::Aggregate(a) if **a == *aggregate))
        .ok_or(CursorError::NotAColumn { position })?;
    let code = type_code(aggregate.ty).ok_or(CursorError::JsonKey)?;

    if let Some(ExprNode::Column(column)) = aggregate.arg.expr() {
        hash.write(&column.source.0.to_le_bytes());
        hash.write(column.name.as_bytes());
    }

    let spot = KeySpot {
        position: index,
        ty: aggregate.ty,
        code,
        nullable: aggregate.function != AggregateFn::Count,
    };

    Ok((spot, aggregate.function.name()))
}

/// Hashes the tables `from` reads and how they are joined. A select of one
/// table hashes as before joins could be paged, so its cursors stay valid.
fn shape(from: &FromClause) -> Fnv {
    let mut hash = Fnv::new();
    let (base, joins) = match from {
        FromClause::Table(table) => (table, &[][..]),
        FromClause::Join { base, joins } => (base, &joins[..]),
    };

    hash.write(base.schema.unwrap_or_default().as_bytes());
    hash.write(&[0]);
    hash.write(base.name.as_bytes());
    for join in joins {
        hash.write(&[1, join.kind as u8]);
        hash.write(join.table.schema.unwrap_or_default().as_bytes());
        hash.write(&[0]);
        hash.write(join.table.name.as_bytes());
    }

    hash
}

/// Whether source `source` of `from` is left-joined, its columns `NULL`
/// where nothing matched.
fn outer(from: &FromClause, source: SourceId) -> bool {
    match from {
        FromClause::Table(_) => false,
        FromClause::Join { joins, .. } => usize::from(source.0)
            .checked_sub(1)
            .and_then(|n| joins.get(n))
            .is_some_and(|join| join.kind == JoinKind::Left),
    }
}

impl Keyset {
    /// The sort keys of `select`, over the columns of `R`.
    pub(crate) fn of<R: Relation>(select: &mut Select) -> Result<Self, CursorError> {
        Self::of_sources(select, &[SourceKeys::of::<R>()])
    }

    /// The sort keys of `select`, a select or join whose source `n` has the
    /// columns and keys `sources[n]`: columns of the sources that fix a
    /// unique key of each, held or reached through a join condition. A key
    /// the projection lacks (a column a `#[derive(Joined)]` struct doesn't
    /// read) is selected after it, where the rows' decoding doesn't look.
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

    /// The sort keys of `select`, over `sources`, grouped into a
    /// `#[derive(Aggregate)]` struct whose fields are named `fields` and
    /// read as `types`, in projection order: fields that hold every
    /// grouping key, or fix it as a column of a source they fix.
    pub(crate) fn of_groups(
        select: &Select,
        sources: &[SourceKeys],
        fields: &[&'static str],
        types: &[FieldKey],
    ) -> Result<Self, CursorError> {
        let mut keys = Vec::with_capacity(select.order_by.len());
        let mut hash = shape(&select.from);

        hash.write(&[2]);
        for field in fields {
            hash.write(field.as_bytes());
            hash.write(&[0]);
        }

        for (position, order) in select.order_by.iter().enumerate() {
            let index = select
                .projection
                .iter()
                .position(|p| *p == order.expr)
                .ok_or(CursorError::NotAColumn { position })?;
            let (Some(name), Some(field)) = (fields.get(index), types.get(index)) else {
                return Err(CursorError::NotAColumn { position });
            };
            let code = match field.json {
                false => type_code(field.ty),
                true => None,
            }
            .ok_or(CursorError::JsonKey)?;

            hash.write(&[0]);
            hash.write(name.as_bytes());
            hash.write(&[code, order.direction as u8]);
            keys.push(Key {
                expr: order.expr.clone(),
                name,
                position: index,
                ty: field.ty,
                nullable: field.nullable,
                direction: order.direction,
            });
        }

        let unique = fixed_by(&select.from, sources, columns(&keys), |fixed| {
            select.group_by.iter().all(|group| {
                keys.iter().any(|k| k.expr == *group)
                    || matches!(group, ExprNode::Column(c) if fixed.column(&source_column(c)))
            })
        });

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
