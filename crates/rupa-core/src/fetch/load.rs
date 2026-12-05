//! Streaming rows that load `#[loaded]` fields: the stream reads one batch
//! of base rows, runs the statements loading their fields beside the open
//! cursor (`RowCursor::run_beside`), and only then yields the batch's
//! items. [`Loader`] holds the batch; `Decode` and `DecodeStream` drive it.

use std::collections::VecDeque;
use std::num::NonZeroUsize;
#[cfg(feature = "async")]
use std::task::{Context, Poll, ready};

use super::Fetch;
use crate::entity::FromRow;
use crate::error::ResultError;
use crate::exec::Outcome;
use crate::ir::Statement;
use crate::model::{BatchLoads, Chain, LoadError, StreamLoads, read_link};
use crate::query::Expect;
#[cfg(feature = "async")]
use crate::row::AsyncRowCursor;
use crate::row::Row;
#[cfg(feature = "sync")]
use crate::row::RowCursor;
use crate::value::{SqlType, Value};

/// How many base rows a stream of single rows reads before it loads their
/// fields: one statement per field and batch, so a larger batch means
/// fewer statements and more rows held at once.
pub(crate) const LOAD_BATCH: NonZeroUsize = NonZeroUsize::new(256).expect("not zero");

/// How a streamed result decodes: its item batch size and, for rows with
/// `#[loaded]` fields, how they load.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Plan {
    pub(crate) batch: Option<NonZeroUsize>,
    pub(crate) loads: Option<StreamLoads>,
}

impl Plan {
    /// How many rows the cursor should fetch at a time: the item batch
    /// size, or, for rows that load fields, the batch they load in.
    pub(crate) fn fetch(&self) -> Option<NonZeroUsize> {
        match self.loads {
            Some(_) => Some(self.batch.unwrap_or(LOAD_BATCH)),
            None => self.batch,
        }
    }

    /// Whether the cursor should own a read-only snapshot, if it runs
    /// outside a transaction.
    pub(crate) fn snapshot(&self) -> bool {
        self.loads.is_some_and(|loads| loads.snapshot())
    }
}

/// Where a [`Loader`] is in its batch.
#[cfg(feature = "async")]
#[derive(Debug, Clone, Copy)]
enum Phase {
    Reading,
    Starting,
    Loading,
    Ending,
    Ended,
}

/// One batch of base rows and the statements loading their fields, and
/// the items of the batches loaded so far.
pub(super) struct Loader<T: Fetch> {
    loads: BatchLoads<T::Row>,
    at: usize,
    max_params: usize,
    types: Vec<SqlType>,
    fetch: usize,
    item: usize,
    rows: Vec<T::Row>,
    keys: Vec<Value>,
    chain: Option<Box<dyn Chain<Vec<T::Row>>>>,
    pending: Vec<T::Row>,
    ready: VecDeque<T>,
    eof: bool,
    done: bool,
    #[cfg(feature = "async")]
    phase: Phase,
}

impl<T: Fetch> Loader<T> {
    /// The loader of `plan`'s rows; `Ok(None)` when they load nothing, and
    /// an error when they should but `T::Row` can't (a hand-written
    /// `FromRow` for a model's select).
    pub(super) fn new(plan: Plan) -> Result<Option<Box<Self>>, ResultError> {
        let Some(streams) = plan.loads else {
            return Ok(None);
        };
        let loads = T::Row::batch_loads().ok_or(LoadError::Unloaded)?;

        Ok(Some(Box::new(Self {
            loads,
            at: streams.at(),
            max_params: streams.max_params(),
            types: loads.types(),
            fetch: plan.fetch().map_or(1, NonZeroUsize::get),
            item: plan.batch.map_or(1, NonZeroUsize::get),
            rows: Vec::new(),
            keys: Vec::new(),
            chain: None,
            pending: Vec::new(),
            ready: VecDeque::new(),
            eof: false,
            done: false,
            #[cfg(feature = "async")]
            phase: Phase::Reading,
        })))
    }

    /// The next item of a loaded batch.
    pub(super) fn pop(&mut self) -> Option<T> {
        self.ready.pop_front()
    }

    /// Whether every row was read and every item handed out but those in
    /// [`pop`](Self::pop).
    pub(super) fn is_done(&self) -> bool {
        self.done
    }

    /// Records `row`'s link values and decodes it into the batch.
    fn take(&mut self, row: &dyn Row) -> Result<(), ResultError> {
        read_link(row, self.at, &self.types, &mut self.keys)?;
        self.rows.push(T::Row::from_row(row)?);

        Ok(())
    }

    fn is_full(&self) -> bool {
        self.rows.len() >= self.fetch
    }

    /// Starts loading the batch's fields.
    fn start(&mut self) -> Result<(), ResultError> {
        let keys = std::mem::take(&mut self.keys);

        self.chain = match self.rows.is_empty() {
            true => None,
            false => self.loads.start(&mut self.rows, keys, self.max_params)?,
        };

        Ok(())
    }

    /// The statement loading the batch's fields to run next.
    fn statement(&self) -> Option<&Statement> {
        self.chain.as_deref().map(Chain::statement)
    }

    /// Reads the outcome of [`statement`](Self::statement) into the batch.
    fn feed(&mut self, outcome: Outcome) -> Result<(), ResultError> {
        let Some(chain) = &mut self.chain else {
            return Ok(());
        };

        if chain.feed(&mut self.rows, outcome)? {
            self.chain = None;
        }

        Ok(())
    }

    /// Hands the loaded batch's rows to the items; after the last batch,
    /// the last, shorter item too.
    fn flush(&mut self) {
        for row in self.rows.drain(..) {
            if let Some(item) = T::push(&mut self.pending, row, self.item) {
                self.ready.push_back(item);
            }
        }

        if self.eof {
            self.ready.extend(T::finish(&mut self.pending));
        }
    }

    /// Reads one batch from `cursor`, loads its fields with statements run
    /// beside it, and hands its rows to the items.
    #[cfg(feature = "sync")]
    pub(super) fn fill<C, E>(&mut self, cursor: &mut C) -> Result<(), E>
    where
        C: RowCursor,
        E: From<C::Error> + From<ResultError>,
    {
        while !self.is_full() {
            match cursor.next_row() {
                None => {
                    self.eof = true;

                    break;
                }
                Some(Err(e)) => return Err(E::from(e)),
                Some(Ok(row)) => self.take(row)?,
            }
        }

        self.start()?;

        while let Some(statement) = self.statement() {
            let outcome = cursor
                .run_beside(statement, Expect::Many)
                .ok_or(ResultError::from(LoadError::Beside))??;

            self.feed(outcome)?;
        }

        self.flush();
        self.done = self.eof;

        Ok(())
    }

    /// [`fill`](Self::fill) for an async cursor: ready once a batch is
    /// loaded, and after the last one once the cursor has ended its
    /// snapshot (`AsyncRowCursor::poll_end`).
    #[cfg(feature = "async")]
    pub(super) fn poll_fill<C, E>(
        &mut self,
        cursor: &mut C,
        cx: &mut Context<'_>,
    ) -> Poll<Result<(), E>>
    where
        C: AsyncRowCursor,
        E: From<C::Error> + From<ResultError>,
    {
        loop {
            match self.phase {
                Phase::Reading => match ready!(cursor.poll_next_row(cx)) {
                    None => {
                        self.eof = true;
                        self.phase = Phase::Starting;
                    }
                    Some(Err(e)) => return Poll::Ready(Err(E::from(e))),
                    Some(Ok(row)) => {
                        self.take(row)?;

                        if self.is_full() {
                            self.phase = Phase::Starting;
                        }
                    }
                },
                Phase::Starting => {
                    self.start()?;
                    self.phase = Phase::Loading;
                }
                Phase::Loading => {
                    let Some(statement) = self.statement() else {
                        self.flush();

                        if self.eof {
                            self.phase = Phase::Ending;

                            continue;
                        }

                        self.phase = Phase::Reading;

                        return Poll::Ready(Ok(()));
                    };
                    let outcome = ready!(cursor.poll_beside(cx, statement, Expect::Many))
                        .ok_or(ResultError::from(LoadError::Beside))??;

                    self.feed(outcome)?;
                }
                Phase::Ending => {
                    ready!(cursor.poll_end(cx))?;
                    self.phase = Phase::Ended;
                    self.done = true;

                    return Poll::Ready(Ok(()));
                }
                Phase::Ended => return Poll::Ready(Ok(())),
            }
        }
    }
}
