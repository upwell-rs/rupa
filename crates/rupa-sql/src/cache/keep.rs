//! Whether a prepared statement is worth keeping in a connection's cache.

/// Whether a driver keeps the statement it prepares from rendered SQL
/// ([`CachedSql::keep`](super::CachedSql::keep)).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Keep {
    /// Later calls are likely to send the same text: the statement stays in
    /// the connection's statement cache.
    Cached,
    /// The text holds a name or SQL made at run time
    /// ([`RawBuilder::ident`](rupa_core::builder::RawBuilder::ident),
    /// [`RawBuilder::sql_unchecked`](rupa_core::builder::RawBuilder::sql_unchecked)):
    /// the statement is prepared for one call and closed after it, so such
    /// texts don't fill the statement cache.
    ///
    /// The `mysql` crate has no prepare that bypasses its cache. There the
    /// statement takes a slot while it runs, and can push one entry out of a
    /// full cache.
    Once,
}

impl Keep {
    /// Whether the statement stays in the connection's statement cache.
    pub const fn is_cached(self) -> bool {
        matches!(self, Self::Cached)
    }
}
