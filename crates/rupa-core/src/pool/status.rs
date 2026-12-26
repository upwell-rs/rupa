//! [`PoolStatus`]: how full a pool is.

/// A snapshot of a pool's occupancy. A third-party `Pool` builds one with the
/// setters:
///
/// ```
/// use rupa_core::PoolStatus;
///
/// let status = PoolStatus::default().max_size(10).size(4).idle(1);
///
/// assert_eq!(status.max_size, 10);
/// assert_eq!(status.size, 4);
/// assert_eq!(status.idle, 1);
/// assert_eq!(status.in_use(), 3);
/// ```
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
