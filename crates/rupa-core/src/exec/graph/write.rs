//! [`Write`]: a graph ready to run, and what running it gives back.

use std::fmt;
use std::marker::PhantomData;

use super::Graph;
#[cfg(any(feature = "sync", feature = "async"))]
use super::script::{Program, ReadBack};
use crate::arity::{Marker, One};
use crate::dialect::DialectId;
use crate::error::ResultError;
use crate::value::Value;

/// A write of one or more models with their nested rows, of several updates,
/// or of rows whose ids are asked for, all or nothing. Executing it gives an
/// `R`.
///
/// `W` says what it writes. For an insert of models `M` into `E`
/// ([`InsertOf<E, M, N>`](InsertOf)), `R` is the id of the one model's own
/// row, or a `Vec` of the ids of several, unless a finisher asks for something
/// else: [`returning_id`](Self::returning_id),
/// [`returning_one`](Self::returning_one),
/// [`returning_all`](Self::returning_all), [`returning`](Self::returning),
/// [`affected`](Self::affected) or `returning_model`, which gives the whole
/// model or models with their nested rows. An update of models
/// ([`UpdateOf<E, M, N>`](UpdateOf)) gives nothing back, unless its
/// `returning_model` asks for the model or models, and one of several shapes
/// gives how many rows it matched. A finished write has the default `W`.
///
/// It runs with [`execute`](crate::exec::Execute::execute), as a query does,
/// on anything that opens transactions (its mode's `Transactional`): a
/// connection, a pool, an open transaction or `Database`.
///
/// A write of several statements runs in a transaction of its own, on one
/// connection. In an open transaction that is a savepoint, so a write that
/// failed leaves the transaction usable. A write of one statement runs as it
/// is: inside a transaction, PostgreSQL aborts that transaction when the
/// statement fails, as for any other statement.
///
/// So what one statement changed is not rolled back when the write fails
/// after it, which takes an entity that does not match its table:
///
/// - an insert has stored its row when the key it gets back turns out to be
///   `NULL`, or what it gets back is not readable as the id or the entity;
/// - an update has changed every row it matched when it fails with
///   [`ResultError::TooManyRows`], because the `#[id]` columns are not unique
///   in the database.
#[must_use = "a write does nothing until it is executed"]
pub struct Write<R, W = ()> {
    pub(super) graph: Graph,
    #[cfg_attr(
        not(any(feature = "sync", feature = "async")),
        expect(dead_code, reason = "only an execution mode runs the graph")
    )]
    yields: Yields,
    #[cfg_attr(
        not(any(feature = "sync", feature = "async")),
        expect(dead_code, reason = "only an execution mode reads the result")
    )]
    read: Read<R>,
    _w: PhantomData<fn() -> W>,
}

/// Has a graph that is to run on a dialect yield what the result of its write
/// is made of.
pub(super) type Yields = fn(&mut Graph, DialectId);

/// How a write makes its result `R` of the values its graph yields.
pub(super) enum Read<R> {
    /// It is those values.
    Values(
        #[cfg_attr(
            not(any(feature = "sync", feature = "async")),
            expect(dead_code, reason = "only an execution mode reads the result")
        )]
        fn(Vec<Value>) -> Result<R, ResultError>,
    ),
    /// It is made of how many of the rows were written.
    Written(
        #[cfg_attr(
            not(any(feature = "sync", feature = "async")),
            expect(dead_code, reason = "only an execution mode reads the result")
        )]
        fn(usize) -> Result<R, ResultError>,
    ),
    /// It is read with more statements, by the keys that the values are.
    #[cfg(any(feature = "sync", feature = "async"))]
    Keys(fn(Vec<Value>, DialectId) -> Box<dyn ReadBack<R>>),
}

/// What a [`Write`] writes that inserts models `M` into `E`, each with its
/// nested rows: [`One`] or [`Many`](crate::Many), as `N` says.
#[derive(Debug, Clone, Copy)]
pub struct InsertOf<E, M, N = One>(Marker<E, M, N>);

/// What a [`Write`] writes that updates the rows of `E` that values `M`
/// identify, with the rows nested in them: [`One`] or [`Many`](crate::Many),
/// as `N` says.
#[derive(Debug, Clone, Copy)]
pub struct UpdateOf<E, M, N = One>(Marker<E, M, N>);

impl<R, W> Write<R, W> {
    /// A write that runs `graph` and makes its result of what the graph
    /// yields, with `read`.
    pub(crate) fn new(graph: Graph, read: fn(Vec<Value>) -> Result<R, ResultError>) -> Self {
        Self::yielding(graph, |_, _| (), read)
    }

    /// A write that runs `graph` and makes its result, with `read`, of what
    /// `yields` has the graph yield. `yields` runs when the write is executed,
    /// for the dialect it then runs on, so that a finisher can still replace
    /// it: a column that is asked for is read back.
    pub(super) fn yielding(
        graph: Graph,
        yields: Yields,
        read: fn(Vec<Value>) -> Result<R, ResultError>,
    ) -> Self {
        Self::with(graph, yields, Read::Values(read))
    }

    /// A write that runs `graph` and makes its result, with `read`, of how
    /// many of its roots were written.
    pub(super) fn counting(graph: Graph, read: fn(usize) -> Result<R, ResultError>) -> Self {
        Self::with(graph, |_, _| (), Read::Written(read))
    }

    /// A write that runs `graph`, and then what `read` makes of the keys that
    /// `yields` has the graph yield.
    #[cfg(any(feature = "sync", feature = "async"))]
    pub(super) fn reading(
        graph: Graph,
        yields: Yields,
        read: fn(Vec<Value>, DialectId) -> Box<dyn ReadBack<R>>,
    ) -> Self {
        Self::with(graph, yields, Read::Keys(read))
    }

    fn with(graph: Graph, yields: Yields, read: Read<R>) -> Self {
        Self {
            graph,
            yields,
            read,
            _w: PhantomData,
        }
    }

    /// The write as it runs.
    #[cfg(any(feature = "sync", feature = "async"))]
    pub(crate) fn finished(self) -> Program<R> {
        Program::new(self.graph, self.yields, self.read)
    }
}

impl<R, W> fmt::Debug for Write<R, W> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Write")
            .field("graph", &self.graph)
            .finish_non_exhaustive()
    }
}
