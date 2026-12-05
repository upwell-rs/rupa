//! `Query<R>`: a built, dialect-free statement plus the result type `R` it yields.
//!
//! Result shapes split into two families so the shape always matches the
//! statement kind:
//! - [`RowsResult`] (`T`, `Option<T>`, `Vec<T>` with `T: FromRow`): selects.
//! - [`AffectedResult`] (`u64`, `bool`): insert / update / delete.
//!
//! `bool` also serves `exists()` selects, which yield one boolean row.
//!
//! Streamed results ([`fetch`](crate::fetch)) are a third family: a
//! `Query<Vec<T>>` becomes one with [`streamed`](Query::streamed),
//! [`batches`](Query::batches) or [`batched`](Query::batched).

use std::fmt;
use std::marker::PhantomData;
use std::num::NonZeroUsize;

use crate::cursor::{CursorError, Keyset};
#[cfg(any(feature = "sync", feature = "async"))]
use crate::dialect::DialectId;
use crate::entity::FromRow;
use crate::error::{ResultError, RowError};
use crate::fetch::{Batch, Rows};
use crate::ir::{Statement, UnboundSlot};
use crate::key::KeyError;
use crate::model::{Hook, LoadError, StreamLoads};
use crate::page::{Page, PagedError};
use crate::row::RowCursor;
use crate::value::{ScalarColumn, SqlType, ValueRef};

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
    /// An upsert's report ([`Upserted`]): at most one row with one column,
    /// from `RETURNING`.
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
}

/// What an upsert of one row did.
///
/// | dialect | `do_update` | `do_nothing` |
/// |---|---|---|
/// | PostgreSQL, memory | `Inserted` or `Updated` | `Inserted` or `Skipped` |
/// | SQLite | refused | `Inserted` or `Skipped` |
/// | MySQL | refused | refused |
///
/// PostgreSQL tells an inserted row from an updated one by its `xmax`
/// system column. SQLite cannot tell them apart. MySQL reports only an
/// affected-row count, and under `CLIENT_FOUND_ROWS` a count of 1 means
/// either inserted or matched and left unchanged. A refused `outcome()`
/// fails with `ConflictError::OutcomeUnknown` before it runs; `affected()`
/// still works.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Upserted {
    /// No row had the key: the row was inserted.
    Inserted,
    /// A row had the key and was updated.
    Updated,
    /// A row had the key and `do_nothing` left it as it was.
    Skipped,
}

/// Rows come from `RETURNING` with one column: `true` for an inserted row,
/// `false` for an updated one; no row when `do_nothing` skipped it.
impl QueryResult for Upserted {
    fn from_output(output: Output<'_>) -> Result<Self, ResultError> {
        let cursor = match output {
            Output::Affected(_) => return Err(ResultError::ShapeMismatch),
            Output::Rows(cursor) => cursor,
        };
        let Some(row) = cursor.next_row() else {
            return Ok(Upserted::Skipped);
        };
        let outcome = match bool::from_value(row?.get(0, SqlType::Bool)?)? {
            true => Upserted::Inserted,
            false => Upserted::Updated,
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
    refused: Option<KeyError>,
    batch: Option<NonZeroUsize>,
    keyset: Option<Box<Keyset>>,
    counted: Option<Page>,
    page_refused: Option<ResultError>,
    loads: Option<Hook<R>>,
    streams: Option<StreamLoads>,
    _r: PhantomData<fn() -> R>,
}

impl<R> Clone for Query<R> {
    fn clone(&self) -> Self {
        Self {
            batch: self.batch,
            keyset: self.keyset.clone(),
            counted: self.counted,
            page_refused: self.page_refused.clone(),
            loads: self.loads,
            streams: self.streams,
            ..Self::new(self.statement.clone(), self.expect).refusing(self.refused.clone())
        }
    }
}

impl<R> fmt::Debug for Query<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Query")
            .field("result", &std::any::type_name::<R>())
            .field("expect", &self.expect)
            .field("statement", &self.statement)
            .field("refused", &self.refused)
            .field("batch", &self.batch)
            .field("keyset", &self.keyset)
            .field("counted", &self.counted)
            .field("page_refused", &self.page_refused)
            .field("loads", &(self.loads.is_some() || self.streams.is_some()))
            .finish()
    }
}

impl<R> Query<R> {
    pub(crate) fn new(statement: Statement, expect: Expect) -> Self {
        Self {
            statement,
            expect,
            refused: None,
            batch: None,
            keyset: None,
            counted: None,
            page_refused: None,
            loads: None,
            streams: None,
            _r: PhantomData,
        }
    }

    /// Loads the `#[loaded]` fields of the rows this query decodes, with
    /// `hook`; `None` when the rows have none.
    pub(crate) fn loading(mut self, hook: Option<Hook<R>>) -> Self {
        self.loads = hook;
        self
    }

    /// How the rows' `#[loaded]` fields load, if they have any.
    pub(crate) fn loads(&self) -> Option<Hook<R>> {
        self.loads
    }

    /// Whether this query's statements run in one read-only snapshot
    /// ([`TxAccess::Snapshot`](crate::ir::TxAccess::Snapshot)) when it
    /// runs outside a transaction. A query of a model with `#[loaded]`
    /// fields reads its rows, then their related rows, with more
    /// statements; in a snapshot every one of them sees the database as
    /// the first one did. It defaults to the model's `#[model(snapshot =
    /// ..)]`, which defaults to `true`, and means nothing for a query of
    /// one statement.
    ///
    /// Inside a transaction the statements run in the transaction, as
    /// they are. Without a snapshot they run one after another on the same
    /// connection, each seeing what was committed before it ran. Erased
    /// handles (`Database`, `BoxExecutor`) run them one by one without a
    /// snapshot, a pooled connection each.
    #[must_use]
    pub fn snapshot(mut self, snapshot: bool) -> Self {
        self.loads = self.loads.map(|hook| hook.with_snapshot(snapshot));
        self.streams = self.streams.map(|loads| loads.with_snapshot(snapshot));
        self
    }

    /// Whether running this query outside a transaction opens a snapshot
    /// first: see [`snapshot`](Self::snapshot).
    #[cfg(any(feature = "sync", feature = "async"))]
    pub(crate) fn wants_snapshot(&self) -> bool {
        self.loads.is_some_and(|hook| hook.snapshot())
    }

    /// This query with `values` in place of its slots, as a query of its
    /// own. A query built once runs this way when its rows have `#[loaded]`
    /// fields: the statements loading them bind no slots, and the query runs
    /// them, in a snapshot, as any query does.
    pub(crate) fn bind_slots(&self, values: &[ValueRef<'_>]) -> Result<Self, UnboundSlot> {
        Ok(Self {
            batch: self.batch,
            keyset: self.keyset.clone(),
            counted: self.counted,
            page_refused: self.page_refused.clone(),
            loads: self.loads,
            streams: self.streams,
            ..Self::new(self.statement.bind_slots(values)?, self.expect)
                .refusing(self.refused.clone())
        })
    }

    /// The query, with its keys chunked under `dialect`'s parameter limit.
    #[cfg(any(feature = "sync", feature = "async"))]
    pub(crate) fn in_dialect(mut self, dialect: DialectId) -> Self {
        self.loads = self.loads.map(|hook| hook.in_dialect(dialect));
        self.streams = self.streams.map(|loads| loads.in_dialect(dialect));
        self
    }

    /// A keyset-paginated query: its pages decode with `keyset`, or it is
    /// refused with `refused`.
    pub(crate) fn paginated(
        mut self,
        keyset: Option<Keyset>,
        refused: Option<CursorError>,
    ) -> Self {
        self.keyset = keyset.map(Box::new);
        self.page_refused = refused.map(ResultError::Cursor);
        self
    }

    /// A query of one [`Paged`](crate::page::Paged) page: its rows decode
    /// with `page`, or it is refused with `refused`.
    pub(crate) fn counting(mut self, page: Option<Page>, refused: Option<PagedError>) -> Self {
        self.counted = page;
        self.page_refused = refused.map(ResultError::Paged);
        self
    }

    /// The page a [`Paged`](crate::page::Paged) result decodes with.
    pub(crate) fn counted(&self) -> Option<Page> {
        self.counted
    }

    /// The sort keys a [`CursorPage`](crate::cursor::CursorPage) decodes
    /// with. Not public API.
    #[doc(hidden)]
    pub fn keyset(&self) -> Option<&Keyset> {
        self.keyset.as_deref()
    }

    /// The same statement, labelled with another result type, streamed in
    /// batches of `batch` rows (`None`: one row per item).
    fn stream_with<S>(self, batch: Option<NonZeroUsize>) -> Query<S> {
        Query {
            statement: self.statement,
            expect: Expect::Many,
            refused: self.refused,
            batch,
            keyset: None,
            counted: None,
            page_refused: self.page_refused,
            loads: None,
            streams: self.loads.map(|hook| hook.streamed()).or(self.streams),
            _r: PhantomData,
        }
    }

    /// Marks the query as refused when its key cannot identify a row.
    pub(crate) fn refusing(mut self, refused: Option<KeyError>) -> Self {
        self.refused = refused;
        self
    }

    /// Why this query must not run: a by-id key that cannot identify a row
    /// (text longer than a `VarChar<N>` id). Its statement then filters on
    /// `FALSE`.
    pub fn refused(&self) -> Option<&KeyError> {
        self.refused.as_ref()
    }

    /// Fails with [`ResultError::Key`] if the query is [refused](Self::refused),
    /// with [`ResultError::Cursor`] if its cursor or sort keys were, and
    /// with [`ResultError::Paged`] if its page was.
    /// `query.execute` and every runner in rupa check it before they send
    /// the statement; code that runs [`statement`](Self::statement) itself
    /// should too.
    pub fn ensure_runnable(&self) -> Result<(), ResultError> {
        if let Some(error) = &self.refused {
            return Err(ResultError::Key(error.clone()));
        }

        match &self.page_refused {
            None => Ok(()),
            Some(error) => Err(error.clone()),
        }
    }

    /// How a streamed query's rows load their `#[loaded]` fields, if they
    /// have any.
    #[cfg(any(feature = "sync", feature = "async"))]
    pub(crate) fn streams(&self) -> Option<StreamLoads> {
        self.streams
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

    /// The batch size of a streamed query whose items are batches
    /// ([`batches`](Query::batches), [`batched`](Query::batched)); `None`
    /// for every other query.
    pub fn batch(&self) -> Option<NonZeroUsize> {
        self.batch
    }
}

/// Streaming: the rows of a `Query<Vec<T>>` read one at a time or in
/// batches while borrowing the connection, with `query.execute(&tx)` on a
/// `Portal`. See
/// [`fetch`](crate::fetch).
impl<T: FromRow + Send> Query<Vec<T>> {
    /// Streams the rows one at a time: run it with `query.execute(&tx)` and get an
    /// iterator (sync) or a stream (async) of `T`. Return it as
    /// `Query<impl Iterator<Item = T>>` or `Query<impl Stream<Item = T>>`.
    ///
    /// A model with `#[loaded]` fields streams in batches of 256 rows, each
    /// loaded before it is yielded. On some backends the rest of the base
    /// result is read into memory first: see
    /// [Rows with `#[loaded]` fields](crate::fetch#rows-with-loaded-fields).
    pub fn streamed(self) -> Query<Rows<T>> {
        self.stream_with(None)
    }

    /// Streams the rows in batches of `size` (`Vec<T>`, the last one
    /// shorter). Return it as `Query<impl Iterator<Item = Vec<T>>>` or the
    /// `Stream` form.
    ///
    /// For a model with `#[loaded]` fields, see
    /// [Rows with `#[loaded]` fields](crate::fetch#rows-with-loaded-fields):
    /// on some backends the rest of the base result is read into memory
    /// first.
    pub fn batches(self, size: NonZeroUsize) -> Query<Rows<Vec<T>>> {
        self.stream_with(Some(size))
    }

    /// Streams the rows in batches of `N` ([`Batch<N, T>`], the last one
    /// shorter). `N` is usually inferred from the return type,
    /// `Query<impl Iterator<Item = Batch<N, T>>>`.
    ///
    /// `batched::<0>()` fails to build. It is a constant evaluated when the
    /// code is generated, so `cargo build` reports it and `cargo check`
    /// does not:
    ///
    /// ```compile_fail,E0080
    /// # use rupa_core::{FromRow, ResultError, Row, raw};
    /// # struct Id;
    /// # impl FromRow for Id {
    /// #     fn from_row(_: &dyn Row) -> Result<Self, ResultError> { Ok(Id) }
    /// # }
    /// let empty = raw().sql("SELECT 1").rows::<Vec<Id>>().batched::<0>();
    /// ```
    pub fn batched<const N: usize>(self) -> Query<Rows<Batch<N, T>>> {
        let size = const {
            NonZeroUsize::new(N).expect("`Batch<0, T>` holds no rows: N must be at least 1")
        };

        self.stream_with(Some(size))
    }
}

impl<R: QueryResult> Query<R> {
    /// Shapes executor output into `R`.
    ///
    /// A [`Paged`](crate::page::Paged) page past the end has no row to
    /// read its total from and fails with [`PagedError::Uncounted`]:
    /// [`finish`](Self::finish) counts it with a second statement.
    pub fn decode(&self, output: Output<'_>) -> Result<R, ResultError> {
        if self.loads.is_some() {
            return Err(LoadError::Unloaded.into());
        }

        let mut result = R::from_output_in(output, self)?;

        match result.uncounted() {
            None => Ok(result),
            Some(_) => Err(PagedError::Uncounted.into()),
        }
    }
}

/// What an executor produced for a statement.
pub enum Output<'a> {
    /// Rows of a row-returning statement.
    Rows(&'a mut dyn RowCursor<Error = RowError>),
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

    /// Shapes executor output into `Self`, given the query that produced
    /// it. Only a [`CursorPage`](crate::cursor::CursorPage) (its sort keys)
    /// and a [`Paged`](crate::page::Paged) (its page) read the query. Not
    /// public API.
    #[doc(hidden)]
    fn from_output_in(output: Output<'_>, query: &Query<Self>) -> Result<Self, ResultError> {
        let _ = query;

        Self::from_output(output)
    }

    /// The total this result still needs counted by a second statement: a
    /// [`Paged`](crate::page::Paged) page past the end. Not public API.
    #[doc(hidden)]
    fn uncounted(&mut self) -> Option<&mut i64> {
        None
    }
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

    /// The decoded rows, in order: what loading a model's `#[loaded]`
    /// fields fills in.
    #[doc(hidden)]
    fn items(&mut self) -> &mut [Self::Item];
}

/// Result types for row-modifying statements.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a result type for insert, update or delete",
    note = "row-modifying queries return `u64` (affected rows) or `bool` (any row affected)"
)]
pub trait AffectedResult: QueryResult {
    /// Whether the result reads only whether any row was affected (`bool`)
    /// rather than the count, which an upsert on MySQL cannot always tell.
    #[doc(hidden)]
    const ANY_ROW: bool = false;
}

fn rows(output: Output<'_>) -> Result<&mut dyn RowCursor<Error = RowError>, ResultError> {
    match output {
        Output::Rows(c) => Ok(c),
        Output::Affected(_) => Err(ResultError::ShapeMismatch),
    }
}

fn next<T: FromRow>(
    cursor: &mut dyn RowCursor<Error = RowError>,
) -> Result<Option<T>, ResultError> {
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

    fn items(&mut self) -> &mut [T] {
        std::slice::from_mut(self)
    }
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

    fn items(&mut self) -> &mut [T] {
        self.as_mut_slice()
    }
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

    fn items(&mut self) -> &mut [T] {
        self
    }
}

/// One nullable value per row, from a single projected expression
/// ([`SelectBuilder::column`](crate::builder::SelectBuilder::column) of a
/// nullable column or of `sum`, `min`, ..): `NULL` is `None`.
impl<T: ScalarColumn> QueryResult for Vec<Option<T>> {
    fn from_output(output: Output<'_>) -> Result<Self, ResultError> {
        let cursor = rows(output)?;
        let mut out = Vec::new();
        while let Some(row) = cursor.next_row() {
            out.push(Option::<T>::from_value(row?.get(0, T::SQL_TYPE)?)?);
        }

        Ok(out)
    }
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
impl AffectedResult for bool {
    const ANY_ROW: bool = true;
}
