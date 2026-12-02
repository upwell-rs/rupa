//! The items a streamed result yields ([`Fetch`]), the batch type
//! [`Batch`], and the label [`Rows`] streamed queries carry.

use std::fmt;
use std::marker::PhantomData;
use std::mem;
use std::ops::Deref;
#[cfg(feature = "async")]
use std::pin::Pin;
#[cfg(feature = "async")]
use std::task::{Context, Poll};

use crate::entity::FromRow;

/// Rows reserved up front for a batch, at most: a large batch size grows
/// its buffer as rows arrive instead of reserving it all for a short result.
const MAX_RESERVE: usize = 1024;

/// How a streamed result groups its rows into items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Batching {
    /// One row per item: `T`.
    Row,
    /// Batches whose size the query carries: `Vec<T>`, built by
    /// [`Query::batches`](crate::query::Query::batches).
    Runtime,
    /// Batches whose size is fixed at compile time: [`Batch<N, T>`].
    Fixed(usize),
}

/// An item of a streamed result: a row `T`, a batch `Vec<T>` or a batch
/// [`Batch<N, T>`], with `T: FromRow`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not an item of a streamed result",
    note = "streamed queries yield `T`, `Vec<T>` or `Batch<N, T>`, with `T: FromRow + Send`"
)]
pub trait Fetch: Sized + Send {
    /// The type each row decodes into.
    type Row: FromRow + Send;

    /// How rows are grouped into items. `Batch<0, T>` fails to compile here.
    const BATCHING: Batching;

    /// Adds `row` to `pending`, the rows of the item being built, and
    /// returns the item once it holds `size` rows. Not public API.
    #[doc(hidden)]
    fn push(pending: &mut Vec<Self::Row>, row: Self::Row, size: usize) -> Option<Self>;

    /// The last, shorter item from the rows left in `pending` after the last
    /// row, if any. Not public API.
    #[doc(hidden)]
    fn finish(pending: &mut Vec<Self::Row>) -> Option<Self>;
}

impl<T: FromRow + Send> Fetch for T {
    type Row = T;

    const BATCHING: Batching = Batching::Row;

    fn push(_pending: &mut Vec<T>, row: T, _size: usize) -> Option<T> {
        Some(row)
    }

    fn finish(_pending: &mut Vec<T>) -> Option<T> {
        None
    }
}

impl<T: FromRow + Send> Fetch for Vec<T> {
    type Row = T;

    const BATCHING: Batching = Batching::Runtime;

    fn push(pending: &mut Vec<T>, row: T, size: usize) -> Option<Vec<T>> {
        group(pending, row, size)
    }

    fn finish(pending: &mut Vec<T>) -> Option<Vec<T>> {
        rest(pending)
    }
}

impl<const N: usize, T: FromRow + Send> Fetch for Batch<N, T> {
    type Row = T;

    const BATCHING: Batching = {
        assert!(N > 0, "`Batch<0, T>` holds no rows: N must be at least 1");

        Batching::Fixed(N)
    };

    fn push(pending: &mut Vec<T>, row: T, _size: usize) -> Option<Self> {
        group(pending, row, N).map(Batch)
    }

    fn finish(pending: &mut Vec<T>) -> Option<Self> {
        rest(pending).map(Batch)
    }
}

/// Adds `row` to `pending`, and takes the batch once it holds `size` rows.
fn group<T>(pending: &mut Vec<T>, row: T, size: usize) -> Option<Vec<T>> {
    if pending.capacity() == 0 {
        pending.reserve_exact(size.min(MAX_RESERVE));
    }

    pending.push(row);

    (pending.len() >= size).then(|| mem::take(pending))
}

/// The rows left in `pending`, as the last batch, unless there are none.
fn rest<T>(pending: &mut Vec<T>) -> Option<Vec<T>> {
    (!pending.is_empty()).then(|| mem::take(pending))
}

/// A batch of at most `N` rows of `T`, from a streamed query whose items are
/// `Batch<N, T>`. Every batch holds `N` rows but the last, which may hold
/// fewer. It derefs to `[T]`; the rows live on the heap, so a large `N` does
/// not sit on the stack.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Batch<const N: usize, T>(Vec<T>);

impl<const N: usize, T> Batch<N, T> {
    /// The rows, by value.
    pub fn into_vec(self) -> Vec<T> {
        self.0
    }
}

impl<const N: usize, T> Deref for Batch<N, T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        &self.0
    }
}

impl<const N: usize, T> From<Batch<N, T>> for Vec<T> {
    fn from(batch: Batch<N, T>) -> Self {
        batch.0
    }
}

impl<const N: usize, T> IntoIterator for Batch<N, T> {
    type Item = T;
    type IntoIter = std::vec::IntoIter<T>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl<'b, const N: usize, T> IntoIterator for &'b Batch<N, T> {
    type Item = &'b T;
    type IntoIter = std::slice::Iter<'b, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

/// The result label of a streamed query: `Query<Rows<I>>` is what
/// [`Query::streamed`](crate::query::Query::streamed), `batches` and `batched`
/// build, and what a `Query<impl Iterator<Item = I>>` or
/// `Query<impl Stream<Item = I>>` erases. It is an empty iterator and an
/// empty stream, never read: the rows come from a `Portal`.
pub struct Rows<I>(PhantomData<fn() -> I>);

impl<I> fmt::Debug for Rows<I> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Rows")
    }
}

impl<I: Fetch> Iterator for Rows<I> {
    type Item = I;

    fn next(&mut self) -> Option<I> {
        None
    }
}

#[cfg(feature = "async")]
impl<I: Fetch> futures_util::stream::Stream for Rows<I> {
    type Item = I;

    fn poll_next(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<I>> {
        Poll::Ready(None)
    }
}
