//! [`RenderCache`]: rendering through the cache, and its counters.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use hashlink::LruCache;
use rupa_core::Value;
use rupa_core::dialect::Dialect;
use rupa_core::ir::Statement;

use super::Keep;
use super::lower::lower_statement;
use super::shape::Shape;
use super::shard::{PassThrough, SHARDS, Shard, hash, lock, shard_capacity};
use crate::writer::Writer;
use crate::{RenderError, Rendered, syntax_for};

/// Shapes the process-wide cache holds by default.
pub const DEFAULT_CAPACITY: usize = 1024;

/// Rendered SQL longer than this (in bytes) is not cached.
pub const MAX_CACHED_SQL_LEN: usize = 16 * 1024;

/// SQL text, shared with the cache, and the values to bind, in placeholder
/// order.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct CachedSql {
    /// The SQL text, with the dialect's placeholders.
    pub sql: Arc<str>,
    /// The values to bind, in placeholder order.
    pub params: Vec<Value>,
    /// Whether a driver keeps the statement it prepares from the text:
    /// [`Keep::Once`] when the text was made at run time.
    pub keep: Keep,
}

impl CachedSql {
    /// The text as far as it may be reported: text made at run time
    /// ([`Keep::Once`]) may contain data, so it never is. `None` stands for
    /// such text.
    #[doc(hidden)]
    pub fn reported(&self) -> Option<&str> {
        match self.keep {
            Keep::Cached => Some(&self.sql),
            Keep::Once => None,
        }
    }
}

/// Counters of a [`RenderCache`], since it was created or [`cleared`](RenderCache::clear).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CacheStats {
    /// Renders served from the cache.
    pub hits: u64,
    /// Cacheable renders that were not cached yet.
    pub misses: u64,
    /// Renders that bypassed the cache (see the [module docs](super)).
    pub bypassed: u64,
    /// Shapes currently cached.
    pub entries: usize,
    /// The most shapes the cache holds.
    pub capacity: usize,
}

pub(super) struct Entry {
    /// The full shape, compared on every hit.
    shape: Box<[u64]>,
    sql: Arc<str>,
    /// For each placeholder, the index of the shape parameter that fills it;
    /// `None` when that is simply the shape's order (the common case).
    plan: Option<Box<[u32]>>,
}

/// A bounded cache of rendered SQL; see the [module docs](super).
pub struct RenderCache {
    shards: Box<[Shard]>,
    capacity: AtomicUsize,
    hits: AtomicU64,
    misses: AtomicU64,
    bypassed: AtomicU64,
}

impl RenderCache {
    /// A cache for at most `capacity` shapes (`0`: render every time).
    pub fn new(capacity: usize) -> Self {
        let shards = (0..SHARDS)
            .map(|_| Mutex::new(LruCache::with_hasher(shard_capacity(capacity), PassThrough)))
            .collect();
        Self {
            shards,
            capacity: AtomicUsize::new(capacity),
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
            bypassed: AtomicU64::new(0),
        }
    }

    /// The most shapes the cache holds.
    pub fn capacity(&self) -> usize {
        self.capacity.load(Ordering::Relaxed)
    }

    /// Changes the capacity (`0` turns caching off), evicting what no longer
    /// fits.
    pub fn set_capacity(&self, capacity: usize) {
        self.capacity.store(capacity, Ordering::Relaxed);
        for shard in self.shards.iter() {
            lock(shard).set_capacity(shard_capacity(capacity));
        }
    }

    /// Forgets every shape and resets the counters.
    pub fn clear(&self) {
        for shard in self.shards.iter() {
            lock(shard).clear();
        }

        for counter in [&self.hits, &self.misses, &self.bypassed] {
            counter.store(0, Ordering::Relaxed);
        }
    }

    /// The cache's counters.
    pub fn stats(&self) -> CacheStats {
        CacheStats {
            hits: self.hits.load(Ordering::Relaxed),
            misses: self.misses.load(Ordering::Relaxed),
            bypassed: self.bypassed.load(Ordering::Relaxed),
            entries: self.shards.iter().map(|s| lock(s).len()).sum(),
            capacity: self.capacity(),
        }
    }

    /// Renders `statement` for `dialect`, reusing the SQL of an earlier
    /// statement of the same shape.
    ///
    /// Re-entered (a DSL lowering rendering SQL itself): use a fresh buffer.
    ///
    /// The shape leaves out the table a column records, so the statement's
    /// sources are checked ([`Statement::check_sources`]) on every call, hit
    /// or miss, before the cache is consulted.
    pub fn render(
        &self,
        statement: &Statement,
        dialect: &dyn Dialect,
    ) -> Result<CachedSql, RenderError> {
        statement.check_sources()?;

        if self.capacity() == 0
            || matches!(statement, Statement::ApplySecurity(_) | Statement::Lock(_))
        {
            return self.render_uncached(statement, dialect);
        }

        TOKENS.with(|buffer| match buffer.try_borrow_mut() {
            Ok(mut tokens) => self.render_shaped(statement, dialect, &mut tokens),
            Err(_) => self.render_shaped(statement, dialect, &mut Vec::new()),
        })
    }

    /// Shape what is actually rendered: the statement with its DSL
    /// calls lowered (see the module docs).
    ///
    /// Miss: render, recording which IR value feeds each placeholder.
    ///
    /// Text made at run time is not in the shape, so it never reaches the
    /// lookup.
    fn render_shaped(
        &self,
        statement: &Statement,
        dialect: &dyn Dialect,
        tokens: &mut Vec<u64>,
    ) -> Result<CachedSql, RenderError> {
        let mut shape = Shape::new(dialect, tokens, false);
        shape.statement(statement);
        if shape.saw_dsl {
            let lowered = lower_statement(statement, dialect)?;
            return self.render_shaped(&lowered, dialect, tokens);
        }

        if shape.run_time_text {
            return self.render_uncached(statement, dialect);
        }

        let values = std::mem::take(&mut shape.values);
        let hash = hash(tokens);
        let shard = &self.shards[hash as usize % SHARDS];

        let cached = lock(shard)
            .get(&hash)
            .filter(|e| *e.shape == **tokens)
            .cloned();
        if let Some(entry) = cached {
            self.hits.fetch_add(1, Ordering::Relaxed);
            let params = match &entry.plan {
                None => values,
                Some(plan) => plan.iter().map(|&i| values[i as usize].clone()).collect(),
            };
            return Ok(CachedSql {
                sql: entry.sql.clone(),
                params,
                keep: Keep::Cached,
            });
        }

        let (rendered, sources) =
            Writer::new(dialect, syntax_for(dialect)?).statement_with_sources(statement)?;
        let plan = (rendered.sql.len() <= MAX_CACHED_SQL_LEN)
            .then(|| {
                let mut scratch = Vec::new();
                let mut recording = Shape::new(dialect, &mut scratch, true);
                recording.statement(statement);
                binding_plan(&recording.refs, &sources)
            })
            .flatten();
        let Some(plan) = plan else {
            return Ok(self.bypass(rendered, Keep::Cached));
        };
        self.misses.fetch_add(1, Ordering::Relaxed);
        let sql: Arc<str> = rendered.sql.into();
        let entry = Arc::new(Entry {
            shape: tokens.as_slice().into(),
            sql: sql.clone(),
            plan,
        });
        lock(shard).insert(hash, entry);

        Ok(CachedSql {
            sql,
            params: rendered.params,
            keep: Keep::Cached,
        })
    }

    /// Renders `statement`, whose sources were checked, past the cache.
    fn render_uncached(
        &self,
        statement: &Statement,
        dialect: &dyn Dialect,
    ) -> Result<CachedSql, RenderError> {
        let (rendered, keep) =
            Writer::new(dialect, syntax_for(dialect)?).statement_with_keep(statement)?;

        Ok(self.bypass(rendered, keep))
    }

    fn bypass(&self, rendered: Rendered, keep: Keep) -> CachedSql {
        self.bypassed.fetch_add(1, Ordering::Relaxed);
        CachedSql {
            sql: rendered.sql.into(),
            params: rendered.params,
            keep,
        }
    }
}

impl Default for RenderCache {
    /// A cache of [`DEFAULT_CAPACITY`] shapes.
    fn default() -> Self {
        Self::new(DEFAULT_CAPACITY)
    }
}

impl std::fmt::Debug for RenderCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RenderCache")
            .field("stats", &self.stats())
            .finish()
    }
}

/// The process-wide render cache that drivers use.
pub fn render_cache() -> &'static RenderCache {
    static CACHE: OnceLock<RenderCache> = OnceLock::new();
    CACHE.get_or_init(RenderCache::default)
}

/// Renders `statement` through the process-wide [`render_cache`].
pub fn render_cached(
    statement: &Statement,
    dialect: &dyn Dialect,
) -> Result<CachedSql, RenderError> {
    render_cache().render(statement, dialect)
}

/// For each placeholder, the index of the shape parameter whose IR value fed
/// it: `Some(None)` when that is the shape's own order, `None` if some
/// placeholder's value isn't a shape parameter at all (uncacheable).
#[allow(clippy::option_option, reason = "uncacheable vs. identity plan")]
fn binding_plan(params: &[&Value], sources: &[*const Value]) -> Option<Option<Box<[u32]>>> {
    let identity = params.len() == sources.len()
        && params
            .iter()
            .zip(sources)
            .all(|(p, s)| std::ptr::eq(*p, *s));
    if identity {
        return Some(None);
    }

    let index: HashMap<*const Value, u32> = params
        .iter()
        .enumerate()
        .map(|(i, v)| (std::ptr::from_ref(*v), u32::try_from(i).unwrap_or(u32::MAX)))
        .collect();
    sources
        .iter()
        .map(|s| index.get(s).copied())
        .collect::<Option<Box<[u32]>>>()
        .map(Some)
}

thread_local! {
    /// Token buffer reused across renders on this thread.
    static TOKENS: std::cell::RefCell<Vec<u64>> = const { std::cell::RefCell::new(Vec::new()) };
}
