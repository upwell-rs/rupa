//! The statements that load `#[loaded]` fields, one at a time: each built
//! from the rows the one before it read.

use crate::dialect::DialectId;
use crate::error::{ResultError, RowError};
use crate::exec::Outcome;
use crate::ir::Statement;
use crate::query::RowsResult;
use crate::row::{Row, RowCursor};
use crate::value::{SqlType, Value};

use super::{Keys, link_types};
use crate::model::traits::Part;

/// How a query's rows load their `#[loaded]` fields: where their link
/// columns start, the model the rows are, whether the statements share a
/// snapshot, and how many parameters one statement may bind.
pub(crate) struct Hook<R> {
    at: usize,
    snapshot: bool,
    max_params: usize,
    types: fn() -> Vec<SqlType>,
    start: Start<R>,
}

/// Starts loading the rows of a result `R` from their link values,
/// binding at most the given number of parameters a statement.
type Start<R> = fn(&mut R, Vec<Value>, usize) -> Result<Next<R>, ResultError>;

impl<R> Clone for Hook<R> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<R> Copy for Hook<R> {}

impl<R> Hook<R> {
    /// The hook of `M` rows decoded into `R`, whose link columns start at
    /// `at`.
    pub(crate) fn of<M>(at: usize) -> Self
    where
        M: Part,
        R: RowsOrPage<M>,
    {
        Self {
            at,
            snapshot: M::SNAPSHOT,
            max_params: DialectId::MIN_MAX_PARAMS,
            types: link_types::<M>,
            start: start::<M, R>,
        }
    }

    /// Where the link columns start.
    pub(crate) fn at(&self) -> usize {
        self.at
    }

    /// Whether the statements run in one snapshot, outside a transaction.
    #[cfg(any(feature = "sync", feature = "async"))]
    pub(crate) fn snapshot(&self) -> bool {
        self.snapshot
    }

    /// The hook, with the statements in one snapshot or not.
    pub(crate) fn with_snapshot(self, snapshot: bool) -> Self {
        Self { snapshot, ..self }
    }

    /// The hook, chunking its keys under `dialect`'s parameter limit.
    #[cfg(any(feature = "sync", feature = "async"))]
    pub(crate) fn in_dialect(self, dialect: DialectId) -> Self {
        Self {
            max_params: dialect.max_params(),
            ..self
        }
    }

    /// What a stream of these rows needs to load their fields: everything
    /// but the result type, which a stream decodes batch by batch.
    pub(crate) fn streamed(&self) -> StreamLoads {
        StreamLoads {
            at: self.at,
            snapshot: self.snapshot,
            max_params: self.max_params,
        }
    }

    /// Decodes rows with `decode` from `cursor`, recording their link
    /// values, and starts loading.
    pub(crate) fn decode(
        &self,
        cursor: &mut dyn RowCursor<Error = RowError>,
        decode: impl FnOnce(&mut dyn RowCursor<Error = RowError>) -> Result<R, ResultError>,
    ) -> Result<(R, Next<R>), ResultError> {
        let types = (self.types)();
        let mut keyed = Keyed {
            inner: cursor,
            at: self.at,
            types: &types,
            keys: Vec::new(),
        };
        let mut result = decode(&mut keyed)?;
        let chain = (self.start)(&mut result, keyed.keys, self.max_params)?;

        Ok((result, chain))
    }
}

/// How a streamed query's rows load their `#[loaded]` fields: a [`Hook`]
/// without its result type. The stream decodes the rows a batch at a time,
/// and the rows' own [`BatchLoads`] start loading each batch.
#[derive(Debug, Clone, Copy)]
#[cfg_attr(
    not(any(feature = "sync", feature = "async")),
    expect(dead_code, reason = "read by the streams only")
)]
pub(crate) struct StreamLoads {
    at: usize,
    snapshot: bool,
    max_params: usize,
}

impl StreamLoads {
    /// Where the link columns start.
    #[cfg(any(feature = "sync", feature = "async"))]
    pub(crate) fn at(&self) -> usize {
        self.at
    }

    /// Whether the statements run in one snapshot, outside a transaction.
    #[cfg(any(feature = "sync", feature = "async"))]
    pub(crate) fn snapshot(&self) -> bool {
        self.snapshot
    }

    /// How many parameters one statement may bind.
    #[cfg(any(feature = "sync", feature = "async"))]
    pub(crate) fn max_params(&self) -> usize {
        self.max_params
    }

    /// The loads, with the statements in one snapshot or not.
    pub(crate) fn with_snapshot(self, snapshot: bool) -> Self {
        Self { snapshot, ..self }
    }

    /// The loads, chunking their keys under `dialect`'s parameter limit.
    #[cfg(any(feature = "sync", feature = "async"))]
    pub(crate) fn in_dialect(self, dialect: DialectId) -> Self {
        Self {
            max_params: dialect.max_params(),
            ..self
        }
    }
}

/// How a batch of streamed `T` rows loads its `#[loaded]` fields: what
/// [`FromRow::batch_loads`](crate::FromRow::batch_loads) returns for a
/// model. Generated code's; not public API.
#[doc(hidden)]
#[cfg_attr(
    not(any(feature = "sync", feature = "async")),
    expect(dead_code, reason = "read by the streams only")
)]
pub struct BatchLoads<T> {
    types: fn() -> Vec<SqlType>,
    start: Start<Vec<T>>,
}

impl<T> Clone for BatchLoads<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for BatchLoads<T> {}

impl<M: Part> BatchLoads<M> {
    /// The loads of the model `M`.
    pub fn of() -> Self {
        Self {
            types: link_types::<M>,
            start: start::<M, Vec<M>>,
        }
    }
}

#[cfg(any(feature = "sync", feature = "async"))]
impl<T> BatchLoads<T> {
    /// The types of the rows' link columns, in order.
    pub(crate) fn types(&self) -> Vec<SqlType> {
        (self.types)()
    }

    /// Starts loading the fields of `rows`, whose link values are `keys`.
    pub(crate) fn start(
        &self,
        rows: &mut Vec<T>,
        keys: Vec<Value>,
        max_params: usize,
    ) -> Result<Next<Vec<T>>, ResultError> {
        (self.start)(rows, keys, max_params)
    }
}

/// Starts loading the `#[loaded]` fields of the `M` rows `result` holds,
/// whose link values are `keys`: those of the rows it kept, when a page
/// read one row more than it holds. One statement binds at most
/// `max_params` parameters.
fn start<M, R>(
    result: &mut R,
    mut keys: Vec<Value>,
    max_params: usize,
) -> Result<Next<R>, ResultError>
where
    M: Part,
    R: RowsOrPage<M>,
{
    let stride = link_types::<M>().len();

    keys.truncate(result.rows().len() * stride);

    let sequence = Sequence::<M>::start(keys, stride, max_params)?;

    Ok(sequence.map(|sequence| Box::new(sequence) as Box<dyn Chain<R>>))
}

/// A cursor that records each row's link values as the rows are decoded.
struct Keyed<'c, 't> {
    inner: &'c mut dyn RowCursor<Error = RowError>,
    at: usize,
    types: &'t [SqlType],
    keys: Vec<Value>,
}

impl RowCursor for Keyed<'_, '_> {
    type Error = RowError;

    fn next_row(&mut self) -> Option<Result<&dyn Row, RowError>> {
        let Self {
            inner,
            at,
            types,
            keys,
        } = self;
        let row = match inner.next_row()? {
            Ok(row) => row,
            Err(error) => return Some(Err(error)),
        };

        match read_link(row, *at, types, keys) {
            Ok(()) => Some(Ok(row)),
            Err(error) => Some(Err(error)),
        }
    }
}

/// Appends the values of `row`'s link columns, `types.len()` of them from
/// `at` on, to `out`.
pub(crate) fn read_link(
    row: &dyn Row,
    at: usize,
    types: &[SqlType],
    out: &mut Vec<Value>,
) -> Result<(), RowError> {
    for (n, ty) in types.iter().enumerate() {
        out.push(row.get(at + n, *ty)?);
    }

    Ok(())
}

/// The rest of a query's statements, if its rows have any to load.
pub(crate) type Next<R> = Option<Box<dyn Chain<R>>>;

/// The statements loading a query's result `R`, one at a time.
pub(crate) trait Chain<R>: Send {
    /// The statement to run next.
    fn statement(&self) -> &Statement;

    /// Reads the outcome of [`statement`](Self::statement) into `result`;
    /// `true` once every field is loaded.
    fn feed(&mut self, result: &mut R, outcome: Outcome) -> Result<bool, ResultError>;
}

/// The statements loading one `#[loaded]` field of `P` rows. Generated
/// code's; not public API.
#[doc(hidden)]
pub trait Level<P>: Send {
    /// The statement to run next.
    fn statement(&self) -> &Statement;

    /// Reads the outcome of [`statement`](Self::statement), placing what
    /// it loaded into `parents`; `true` once the field is loaded.
    fn feed(&mut self, parents: &mut [P], outcome: Outcome) -> Result<bool, ResultError>;
}

/// The statements loading every `#[loaded]` field of `M` rows, a field at
/// a time.
pub(crate) struct Sequence<M: 'static> {
    keys: Vec<Value>,
    stride: usize,
    max_params: usize,
    offset: usize,
    next: usize,
    current: Option<Box<dyn Level<M>>>,
}

impl<M: Part> Sequence<M> {
    /// The sequence loading rows whose link values are `keys`, `stride`
    /// per row, binding at most `max_params` parameters a statement;
    /// `None` when none of them has anything to load.
    pub(super) fn start(
        keys: Vec<Value>,
        stride: usize,
        max_params: usize,
    ) -> Result<Option<Self>, ResultError> {
        let mut sequence = Self {
            keys,
            stride,
            max_params,
            offset: 0,
            next: 0,
            current: None,
        };

        sequence.advance()?;

        Ok(sequence.current.is_some().then_some(sequence))
    }

    /// Begins the next field that has a statement to run.
    fn advance(&mut self) -> Result<(), ResultError> {
        while self.current.is_none() {
            let Some(field) = M::LOADS.get(self.next) else {
                return Ok(());
            };
            let len = field.link().len();
            let keys = Keys {
                values: &self.keys,
                stride: self.stride,
                offset: self.offset,
                len,
                max_params: self.max_params,
            };

            self.current = field.begin(keys)?;
            self.next += 1;
            self.offset += len;
        }

        Ok(())
    }

    pub(super) fn level_statement(&self) -> &Statement {
        self.current
            .as_deref()
            .expect("a running sequence has a field to load")
            .statement()
    }

    pub(super) fn level_feed(
        &mut self,
        parents: &mut [M],
        outcome: Outcome,
    ) -> Result<bool, ResultError> {
        let level = self
            .current
            .as_deref_mut()
            .expect("a running sequence has a field to load");

        if level.feed(parents, outcome)? {
            self.current = None;
            self.advance()?;
        }

        Ok(self.current.is_none())
    }
}

impl<M, R> Chain<R> for Sequence<M>
where
    M: Part,
    R: RowsOrPage<M>,
{
    fn statement(&self) -> &Statement {
        self.level_statement()
    }

    fn feed(&mut self, result: &mut R, outcome: Outcome) -> Result<bool, ResultError> {
        self.level_feed(result.rows(), outcome)
    }
}

/// A result holding `M` rows: a [`RowsResult`], or a page of them.
pub(crate) trait RowsOrPage<M> {
    /// The rows, in order.
    fn rows(&mut self) -> &mut [M];
}

impl<M, R: RowsResult<Item = M>> RowsOrPage<M> for R {
    fn rows(&mut self) -> &mut [M] {
        self.items()
    }
}

impl<M: crate::entity::FromRow> RowsOrPage<M> for crate::page::Paged<M> {
    fn rows(&mut self) -> &mut [M] {
        &mut self.items
    }
}

impl<M: crate::entity::FromRow> RowsOrPage<M> for crate::cursor::CursorPage<M> {
    fn rows(&mut self) -> &mut [M] {
        &mut self.items
    }
}
