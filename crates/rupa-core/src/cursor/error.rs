//! [`CursorError`], why a cursor or its query is refused.

use crate::value::SqlType;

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
    /// over groups, not an aggregate the select reads.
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
    /// A sort key is an enum column, which each backend orders its own way:
    /// by declaration or by the label's text.
    #[error("an enum column cannot be a cursor's sort key; each database orders one differently")]
    EnumKey,
    /// A sort key is a composite column, which only PostgreSQL orders.
    #[error("a composite column cannot be a cursor's sort key; only PostgreSQL orders one")]
    CompositeKey,
    /// A sort key is an array or a set column, which have no order every
    /// backend shares.
    #[error("an array or a set column cannot be a cursor's sort key")]
    CollectionKey,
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
