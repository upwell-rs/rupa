//! Whether a bypassing render's SQL is worth keeping in a driver's cache.

/// Whether a driver may keep the statement prepared from a render.
#[derive(Debug, Clone, Copy)]
pub(super) enum Keep {
    /// The text is likely to come again.
    Cached,
    /// The text holds a name or SQL made at run time.
    Once,
}

impl Keep {
    /// [`CachedSql::reusable`](super::CachedSql::reusable).
    pub(super) fn reusable(self) -> bool {
        matches!(self, Self::Cached)
    }
}
