//! `Query<R>`: a built, dialect-free statement plus the result type `R` it yields.
//!
//! Result shapes split into two families so the shape always matches the
//! statement kind:
//! - [`RowsResult`] (`T`, `Option<T>`, `Vec<T>` with `T: FromRow`): selects.
//! - [`AffectedResult`] (`u64`, `bool`): insert / update / delete.
//!
//! `bool` also serves `exists()` selects, which yield one boolean row.

use std::fmt;
use std::marker::PhantomData;

use crate::dialect::{Capability, Dialect};
use crate::entity::FromRow;
use crate::error::ResultError;
use crate::ir::Statement;
use crate::row::RowCursor;
use crate::value::{ScalarColumn, SqlType};

/// What the executor should expect back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expect {
    /// Any number of rows.
    Many,
    /// Zero or one row; more is [`ResultError::TooManyRows`].
    AtMostOne,
    /// Exactly one row.
    ExactlyOne,
    /// An affected-row count.
    Affected,
    /// One row with one boolean column.
    Exists,
    /// An upsert's report ([`Upserted`]): at most one row with one column
    /// where the dialect has `RETURNING`, an affected-row count where it
    /// does not.
    Upserted,
}

impl Expect {
    /// Rows an executor needs to fetch to decide the result (`None` = all).
    /// `AtMostOne`/`ExactlyOne` need a second row only to detect "too many".
    pub fn fetch_limit(self) -> Option<usize> {
        match self {
            Expect::Many => None,
            Expect::AtMostOne | Expect::ExactlyOne | Expect::Upserted => Some(2),
            Expect::Exists => Some(1),
            Expect::Affected => Some(0),
        }
    }

    /// Whether an executor of `dialect` reports an affected-row count for
    /// this statement rather than its rows.
    pub fn counts_affected(self, dialect: &dyn Dialect) -> bool {
        match self {
            Expect::Affected => true,
            Expect::Upserted => !dialect.supports(Capability::Returning),
            Expect::Many | Expect::AtMostOne | Expect::ExactlyOne | Expect::Exists => false,
        }
    }
}

/// What an upsert of one row did, as far as the dialect can tell.
///
/// | dialect | `do_update` | `do_nothing` |
/// |---|---|---|
/// | PostgreSQL, memory | `Inserted` or `Updated` | `Inserted` or `Skipped` |
/// | SQLite | `Affected(1)` | `Inserted` or `Skipped` |
/// | MySQL | `Affected(n)` | `Affected(n)` |
///
/// PostgreSQL tells an inserted row from an updated one by its `xmax`
/// system column. SQLite cannot tell them apart. MySQL reports only its
/// affected-row count, which rupa's MySQL drivers take with
/// `CLIENT_FOUND_ROWS`: 1 for an inserted row and for an existing row left
/// as it was (by `do_nothing`, or by an update to the same values), 2 for an
/// updated one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Upserted {
    /// No row had the key: the row was inserted.
    Inserted,
    /// A row had the key and was updated.
    Updated,
    /// A row had the key and `do_nothing` left it as it was.
    Skipped,
    /// The dialect cannot tell which happened: the affected-row count it
    /// reported.
    Affected(u64),
}

/// Rows come from `RETURNING` with one column: `true` for an inserted row,
/// `false` for an updated one, `NULL` where the dialect cannot tell; no row
/// when `do_nothing` skipped it.
impl QueryResult for Upserted {
    fn from_output(output: Output<'_>) -> Result<Self, ResultError> {
        let cursor = match output {
            Output::Affected(n) => return Ok(Upserted::Affected(n)),
            Output::Rows(cursor) => cursor,
        };
        let Some(row) = cursor.next_row() else {
            return Ok(Upserted::Skipped);
        };
        let outcome = match row?.get(0, SqlType::Bool)? {
            crate::value::Value::Null(_) => Upserted::Affected(1),
            value => match bool::from_value(value)? {
                true => Upserted::Inserted,
                false => Upserted::Updated,
            },
        };

        match cursor.next_row() {
            None => Ok(outcome),
            Some(_) => Err(ResultError::TooManyRows),
        }
    }
}

/// A built statement plus the result type `R` it yields. Building one
/// never does IO; run it on an executor.
pub struct Query<R> {
    statement: Statement,
    expect: Expect,
    _r: PhantomData<fn() -> R>,
}

impl<R> Clone for Query<R> {
    fn clone(&self) -> Self {
        Self::new(self.statement.clone(), self.expect)
    }
}

impl<R> fmt::Debug for Query<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Query")
            .field("result", &std::any::type_name::<R>())
            .field("expect", &self.expect)
            .field("statement", &self.statement)
            .finish()
    }
}

impl<R> Query<R> {
    pub(crate) fn new(statement: Statement, expect: Expect) -> Self {
        Self {
            statement,
            expect,
            _r: PhantomData,
        }
    }

    /// The statement, for executors and renderers.
    pub fn statement(&self) -> &Statement {
        &self.statement
    }

    /// The statement, by value.
    pub fn into_statement(self) -> Statement {
        self.statement
    }

    /// The result shape `R` needs.
    pub fn expect(&self) -> Expect {
        self.expect
    }
}

impl<R: QueryResult> Query<R> {
    /// Shapes executor output into `R`.
    pub fn decode(&self, output: Output<'_>) -> Result<R, ResultError> {
        R::from_output(output)
    }
}

/// What an executor produced for a statement.
pub enum Output<'a> {
    /// Rows of a row-returning statement.
    Rows(&'a mut dyn RowCursor),
    /// The affected-row count of a row-modifying statement.
    Affected(u64),
}

/// A type a query can return.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a query result type",
    note = "queries return `T`, `Option<T>` or `Vec<T>` (with `T: FromRow`), `u64` or `bool`"
)]
pub trait QueryResult: Sized {
    /// Shapes executor output into `Self`.
    fn from_output(output: Output<'_>) -> Result<Self, ResultError>;
}

/// Result types for row-returning statements.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a result type for a row-returning query",
    note = "selects return `T`, `Option<T>` or `Vec<T>` (with `T: FromRow`)"
)]
pub trait RowsResult: QueryResult {
    /// The decoded row type.
    type Item: FromRow;
    /// The result shape this type needs.
    const EXPECT: Expect;
}

/// Result types for row-modifying statements.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a result type for insert, update or delete",
    note = "row-modifying queries return `u64` (affected rows) or `bool` (any row affected)"
)]
pub trait AffectedResult: QueryResult {}

fn rows(output: Output<'_>) -> Result<&mut dyn RowCursor, ResultError> {
    match output {
        Output::Rows(c) => Ok(c),
        Output::Affected(_) => Err(ResultError::ShapeMismatch),
    }
}

fn next<T: FromRow>(cursor: &mut dyn RowCursor) -> Result<Option<T>, ResultError> {
    match cursor.next_row() {
        None => Ok(None),
        Some(row) => T::from_row(row?).map(Some),
    }
}

impl<T: FromRow> QueryResult for T {
    fn from_output(output: Output<'_>) -> Result<Self, ResultError> {
        let cursor = rows(output)?;
        let first = next::<T>(cursor)?.ok_or(ResultError::NotFound)?;
        match cursor.next_row() {
            None => Ok(first),
            Some(_) => Err(ResultError::TooManyRows),
        }
    }
}
impl<T: FromRow> RowsResult for T {
    type Item = T;
    const EXPECT: Expect = Expect::ExactlyOne;
}

impl<T: FromRow> QueryResult for Option<T> {
    fn from_output(output: Output<'_>) -> Result<Self, ResultError> {
        let cursor = rows(output)?;
        let first = next::<T>(cursor)?;
        match cursor.next_row() {
            Some(_) if first.is_some() => Err(ResultError::TooManyRows),
            _ => Ok(first),
        }
    }
}
impl<T: FromRow> RowsResult for Option<T> {
    type Item = T;
    const EXPECT: Expect = Expect::AtMostOne;
}

impl<T: FromRow> QueryResult for Vec<T> {
    fn from_output(output: Output<'_>) -> Result<Self, ResultError> {
        let cursor = rows(output)?;
        let mut out = Vec::new();
        while let Some(item) = next::<T>(cursor)? {
            out.push(item);
        }

        Ok(out)
    }
}
impl<T: FromRow> RowsResult for Vec<T> {
    type Item = T;
    const EXPECT: Expect = Expect::Many;
}

impl QueryResult for u64 {
    fn from_output(output: Output<'_>) -> Result<Self, ResultError> {
        match output {
            Output::Affected(n) => Ok(n),
            Output::Rows(_) => Err(ResultError::ShapeMismatch),
        }
    }
}
impl AffectedResult for u64 {}

/// For DML: whether any row was affected. For `exists()`: the boolean row.
impl QueryResult for bool {
    fn from_output(output: Output<'_>) -> Result<Self, ResultError> {
        match output {
            Output::Affected(n) => Ok(n > 0),
            Output::Rows(cursor) => {
                let row = cursor.next_row().ok_or(ResultError::NotFound)??;
                Ok(bool::from_value(row.get(0, SqlType::Bool)?)?)
            }
        }
    }
}
impl AffectedResult for bool {}
