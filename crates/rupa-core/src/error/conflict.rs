//! [`ConflictError`]: an upsert that cannot run as written.

use crate::dialect::DialectId;

/// An upsert that cannot run as written. Every backend checks it before
/// executing, so none approximates it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
#[must_use]
pub enum ConflictError {
    /// The conflict target names no column.
    #[error("the conflict target names no column")]
    EmptyTarget,
    /// `do_update_set` without assignments.
    #[error("the conflict action updates no column")]
    EmptyUpdate,
    /// An update reads a column of the proposed row that the insert does
    /// not set, so its value would be the column's default.
    #[error("the conflict action reads `excluded({column})`, which the insert does not set")]
    NotInserted {
        /// The column.
        column: &'static str,
    },
    /// `excluded(..)` outside an upsert's update.
    #[error("`excluded({column})` is only valid in an upsert's update")]
    ExcludedOutsideUpsert {
        /// The column.
        column: &'static str,
    },
    /// Reporting what happened needs exactly one row.
    #[error("an upsert reports its outcome for one row, not {rows}")]
    ReportNeedsOneRow {
        /// The rows the insert has.
        rows: usize,
    },
    /// An outcome report comes back instead of `RETURNING` rows, not with
    /// them.
    #[error("an upsert reports its outcome or returns rows, not both")]
    ReportWithReturning,
    /// The dialect cannot name a constraint as the conflict target (SQLite).
    #[error("dialect {dialect:?} cannot name a constraint as the conflict target")]
    ConstraintTarget {
        /// The dialect.
        dialect: DialectId,
    },
    /// MySQL handles a conflict on any unique key and cannot be told which
    /// one, so the target must be provably the only key the row can conflict
    /// on: the relation declares its unique keys and the target is the only
    /// one besides a generated primary key the insert leaves out.
    #[error(
        "dialect {dialect:?} cannot choose the conflict target, and it is not provably the only unique key; declare the relation's unique keys"
    )]
    AmbiguousTarget {
        /// The dialect.
        dialect: DialectId,
    },
    /// MySQL applies an upsert's assignments in order, each seeing the
    /// earlier ones, where every other backend's see the existing row: an
    /// assignment reading a column an earlier one sets would differ.
    #[error(
        "an assignment reads `{column}` after an earlier one sets it, which MySQL would see updated"
    )]
    AssignmentOrder {
        /// The column.
        column: &'static str,
    },
    /// `outcome()` on a dialect that cannot tell what the upsert did: SQLite
    /// for `do_update` (inserted or updated), MySQL for any upsert (its
    /// count of 1 means inserted or left unchanged). Also a `bool` result of
    /// a MySQL `do_nothing`, which counts a skipped row 1 and would read as
    /// written. Use `affected()`.
    #[error("dialect {dialect:?} cannot tell what this upsert did; use affected()")]
    OutcomeUnknown {
        /// The dialect.
        dialect: DialectId,
    },
    /// The table has the name of the row alias MySQL's upsert reads the
    /// proposed row through (`rupa_excluded`), which would make its columns
    /// ambiguous.
    #[error("dialect {dialect:?} cannot upsert into a table named `{table}`, rupa's row alias")]
    ReservedTable {
        /// The dialect.
        dialect: DialectId,
        /// The table name.
        table: &'static str,
    },
    /// No unique key of the table matches the target (the memory backend,
    /// which knows only the primary key and declared unique keys).
    #[error("no unique key matches the conflict target")]
    UnknownTarget,
}
