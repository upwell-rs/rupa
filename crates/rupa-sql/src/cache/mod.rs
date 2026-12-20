//! Caching rendered SQL by statement *shape*.
//!
//! Rendering a statement (identifier quoting, operator precedence, dialect
//! emulations) costs more than everything else rupa does per query. But most
//! queries an application runs come from a few hundred call sites, and a call
//! site renders the same SQL every time: only the bound values change. This
//! cache renders each shape once per dialect and reuses the text.
//!
//! # What is a shape
//!
//! One pass over the statement emits a token stream: the dialect and its
//! capabilities, every node kind, operator, identifier, JSON path step, cast
//! type and list length, and a bare "parameter here" token for every bound
//! value. That stream is the key, compared exactly on every hit (the hash
//! only picks the bucket), so two statements share an entry only if they
//! render identically.
//!
//! **Parameter values are never part of the key and never stored.** An entry
//! holds the SQL text and a *binding plan*: for each placeholder, the
//! position of the parameter (in the shape's order) that fills it. A hit binds
//! the caller's own values through the plan. Recording the plan on a miss
//! needs no assumption about the order the renderer emits parameters in (some
//! dialects emit one twice): the renderer reports which IR value fed each
//! placeholder.
//!
//! # What is not cached
//!
//! - `ApplySecurity` statements: their parameters are created while rendering.
//!   They run once per transaction anyway.
//! - SQL longer than [`MAX_CACHED_SQL_LEN`] (huge multi-row inserts, long `IN`
//!   lists), so a few large shapes can't crowd out the common ones.
//! - Statements that fail to render (the error is returned, not cached).
//! - Raw SQL with a name or text made at run time, in a subquery too
//!   ([`RawPart::Ident`], [`RawPart::Unchecked`]): each text would take an
//!   entry. Drivers don't keep its prepared statement either
//!   ([`Keep::Once`]).
//!
//! DSL calls are lowered *before* the shape is taken. So the shape is that of
//! the SQL actually rendered, even for a function whose lowering depends on
//! its arguments.
//!
//! # Bounds
//!
//! [`RenderCache`] is an LRU of at most `capacity` shapes, split into shards
//! with a lock each, so concurrent connections rarely contend. The process-wide
//! instance ([`render_cache`]) holds [`DEFAULT_CAPACITY`] shapes. Drivers use
//! it through [`render_cached`]; set its capacity to `0` to turn it off.
//!
//! The cached SQL is shared (`Arc<str>`), which also suits drivers' own
//! prepared-statement caches: they are keyed by this text.
//!
//! [`RawPart::Ident`]: rupa_core::ir::RawPart::Ident
//! [`RawPart::Unchecked`]: rupa_core::ir::RawPart::Unchecked

mod keep;
mod lower;
mod render;
mod shape;
mod shard;
mod tag;

pub use keep::Keep;
pub use render::{
    CacheStats, CachedSql, DEFAULT_CAPACITY, MAX_CACHED_SQL_LEN, RenderCache, render_cache,
    render_cached,
};
