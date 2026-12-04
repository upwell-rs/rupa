//! Repositories: what `#[repository]` builds on.
//!
//! A repository handle holds one [`Connection`](crate::connection::Connection),
//! a pool, a connection or a transaction, in any wrapper, and runs every
//! query on it. A repository opens a transaction on its connection with
//! `open_tx` and joins an open one with `tx`, staying the same repository.
//!
//! A repository method can return a streamed result: `impl Iterator` in a
//! sync repository, `impl Stream` in an async one. It borrows the
//! repository, and only a repository on a transaction or a checked-out
//! connection has it; see `#[repository]`.

#[cfg(feature = "async")]
mod future;
mod stream;
#[cfg(all(test, feature = "async"))]
mod tests;

#[cfg(feature = "async")]
pub use future::RepoFuture;
pub use stream::{ErrInto, RepoIter};
#[cfg(feature = "async")]
pub use stream::{RepoStream, rows_async, stream, stream_dyn};
#[cfg(feature = "sync")]
pub use stream::{rows, rows_dyn};

/// A repository trait object that can be built over a connection `C`.
///
/// `#[repository]` implements it for `dyn Trait` of every repository trait,
/// so DI integrations can provide `Arc<dyn Trait>` over their connections
/// without naming the generated repository types.
pub trait DynRepository<C> {
    /// The repository over `connection`.
    fn over(connection: C) -> std::sync::Arc<Self>;
}
