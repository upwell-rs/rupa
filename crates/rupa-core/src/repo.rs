//! Repositories: what `#[repository]` builds on.
//!
//! A repository handle holds one [`Connection`](crate::connection::Connection),
//! a pool, a connection or a transaction, in any wrapper, and runs every
//! query on it. A repository opens a transaction on its connection with
//! `open_tx` and joins an open one with `tx`, staying the same repository.
//!
//! A repository method can return a streamed result: `impl Iterator` in a
//! sync repository, `impl Stream` in an async one. It can also open the
//! result before it is read: a sync method returning
//! `Result<impl Iterator, E>` opens it when called, and an async
//! repository's `async fn` returning `impl Stream` or
//! `Result<impl Stream, E>` opens it when awaited. It borrows the
//! repository; see `#[repository]`.

#[cfg(feature = "async")]
mod future;
#[cfg(any(feature = "sync", feature = "async"))]
mod method;
#[cfg(any(feature = "sync", feature = "async"))]
mod run;
mod stream;
#[cfg(all(test, feature = "async"))]
mod tests;
#[cfg(any(feature = "sync", feature = "async"))]
mod written;

#[cfg(feature = "async")]
pub use future::RepoFuture;
#[cfg(any(feature = "sync", feature = "async"))]
#[doc(hidden)]
pub use method::{
    InsertQuery, begin, insert_every, insert_once, insert_one, insert_query, listed, update_one,
};
#[cfg(any(feature = "sync", feature = "async"))]
#[doc(hidden)]
pub use run::Run;
pub use stream::{ErrInto, RepoIter};
#[cfg(feature = "async")]
pub use stream::{
    RepoStream, open_stream, open_stream_dyn, open_stream_inline, open_stream_inline_dyn, stream,
    stream_dyn,
};
#[cfg(feature = "sync")]
pub use stream::{open_rows, open_rows_dyn, rows, rows_dyn};
#[cfg(any(feature = "sync", feature = "async"))]
#[doc(hidden)]
pub use written::{Affected, ManyIds, OneId, Returned};

/// A repository trait object that can be built over a connection `C`.
///
/// `#[repository]` implements it for `dyn Trait` of every repository trait,
/// so DI integrations can provide `Arc<dyn Trait>` over their connections
/// without naming the generated repository types.
pub trait DynRepository<C> {
    /// The repository over `connection`.
    fn over(connection: C) -> std::sync::Arc<Self>;
}
