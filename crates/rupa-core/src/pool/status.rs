//! [`PoolStatus`]: how full a pool is.

/// A snapshot of a pool's occupancy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct PoolStatus {
    /// The most connections the pool will open.
    pub max_size: u32,
    /// Connections currently open (idle or in use).
    pub size: u32,
    /// Open connections not in use.
    pub idle: u32,
}

impl PoolStatus {
    /// A snapshot of a pool with `size` open connections, `idle` of them not
    /// in use, out of at most `max_size`; for a third-party
    /// `Pool`.
    ///
    /// ```
    /// use rupa_core::PoolStatus;
    ///
    /// let status = PoolStatus::new(10, 4, 1);
    ///
    /// assert_eq!(status.in_use(), 3);
    /// assert_eq!(status.idle(2).in_use(), 2);
    /// ```
    pub fn new(max_size: u32, size: u32, idle: u32) -> Self {
        Self {
            max_size,
            size,
            idle,
        }
    }

    /// Sets [`max_size`](Self::max_size).
    pub fn max_size(mut self, n: u32) -> Self {
        self.max_size = n;
        self
    }

    /// Sets [`size`](Self::size).
    pub fn size(mut self, n: u32) -> Self {
        self.size = n;
        self
    }

    /// Sets [`idle`](Self::idle).
    pub fn idle(mut self, n: u32) -> Self {
        self.idle = n;
        self
    }

    /// Connections currently checked out.
    pub fn in_use(&self) -> u32 {
        self.size.saturating_sub(self.idle)
    }
}
