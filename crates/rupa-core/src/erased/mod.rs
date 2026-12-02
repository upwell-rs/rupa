//! Executors and transactions chosen at run time.
//!
//! Each mode's `Executor` and `Transactional` are generic-friendly but not
//! dyn-compatible (generic methods, `impl Future` returns, a
//! lifetime-generic `Tx<'t>`). Each mode module erases its own, with the
//! same names in both:
//!
//! | static | erased | dyn-compatible trait |
//! |---|---|---|
//! | `E: Executor + Transactional` | `BoxExecutor` | `DynExecutor` |
//! | `E::Tx<'t>` | `BoxTx<'t>` | `DynTransaction` |
//!
//! The boxed types implement the static traits again, with
//! `Dialect = DynDialect` and `Error = rupa::DatabaseError`, so repositories run on them
//! unchanged, and `begin` on a boxed executor returns a boxed transaction.
//!
//! Capabilities of an erased executor are checked at run time
//! (`dialect().supports(..)`): [`DynDialect`](crate::dialect::DynDialect) implements no `Supports<_>`, so
//! statically gated APIs (`begin_with_security`, `requires = ..` DSL
//! functions) don't compile against it. Their runtime-checked variants
//! (`try_begin_with_security`, runtime DSL functions) do.

#[cfg(feature = "async")]
pub(crate) mod asynchronous;
#[cfg(feature = "sync")]
pub(crate) mod sync;

// Build shims: the old names at the old paths, until every dependant uses
// the mode modules. Not public API.
#[cfg(feature = "async")]
#[doc(hidden)]
pub use asynchronous::{
    BoxExecutor as BoxAsyncExecutor, BoxTx as BoxAsyncTx, DynExecutor as DynAsyncExecutor,
    DynTransaction as DynAsyncTransaction,
};
#[cfg(feature = "sync")]
#[doc(hidden)]
pub use sync::{BoxExecutor, BoxTx, DynExecutor, DynTransaction};
