//! [`Connection`]: one trait for everything a statement can run on.
//!
//! A pool, a single connection and a transaction are all connections, and so
//! is any `&`, `&mut`, `Box`, `Rc` or `Arc` of one. Code generic over
//! `C: Connection` runs a query with [`complete`](Connection::complete), a
//! rendered statement with [`run_statement`](Connection::run_statement), and
//! opens a transaction (or a savepoint, on a transaction) with
//! [`begin_tx`](Connection::begin_tx), the same way in sync and async code.
//! Repositories hold one and use nothing else.
//!
//! A transaction a connection opened is an [`OpenTransaction`] too: it
//! ends with [`end_tx`](OpenTransaction::end_tx), committed or rolled back.
//!
//! A transaction or a checked-out connection streams too: in code generic
//! over both modes it is a `PortalConnection` (feature `async`), whose
//! streamed results are `Stream`s, and behind `&dyn` a [`DynPortal`].
//!
//! These methods return a future. A sync connection (`Mode = Immediate`)
//! returns futures that are already complete, so sync code takes their
//! value with `now` and no runtime; an async one (`Mode = Awaited`) returns
//! futures to `.await`. Nothing is boxed either way.
//!
//! Drivers do not implement this trait. It follows from the mode's own
//! traits, `Executor` and `Transactional` of the `sync` or the
//! `asynchronous` module. Application code that knows its mode keeps using
//! those directly: `pool.begin()?`, `tx.commit().await?`.

mod borrowed;
mod complete;
mod end;
mod mode;
mod portal;
#[cfg(feature = "async")]
mod stream;
mod traits;

pub use borrowed::{DynConnection, DynMode, RepoOn};
#[cfg(feature = "sync")]
#[doc(hidden)]
pub use borrowed::{complete_dyn, complete_static_dyn, complete_write_dyn};
#[cfg(feature = "async")]
#[doc(hidden)]
pub use borrowed::{complete_dyn_awaited, complete_static_dyn_awaited, complete_write_dyn_awaited};
pub use complete::complete_static;
#[cfg(any(feature = "sync", feature = "async"))]
#[doc(hidden)]
pub use complete::complete_write;
#[cfg(feature = "sync")]
#[doc(hidden)]
pub use complete::complete_write_now;
#[cfg(feature = "sync")]
pub use complete::{complete_now, complete_static_now};
#[doc(hidden)]
pub use end::Ends;
pub use end::{OpenTransaction, TxEnd};
#[doc(hidden)]
pub use mode::{Mode, Token};
pub use portal::DynPortal;
#[cfg(feature = "async")]
pub use stream::PortalConnection;
#[cfg(feature = "async")]
#[doc(hidden)]
pub use stream::StreamMode;
pub use traits::Connection;
