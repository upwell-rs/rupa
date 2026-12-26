//! [`Slow`]: from when on a statement counts as slow.

use std::time::Duration;

use crate::config::PoolConfig;

/// From when on a statement counts as slow; never by default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Slow(Option<Duration>);

impl Slow {
    /// The threshold of a pool's connections: the one `config` sets, or else
    /// this, the pool manager's own.
    #[must_use]
    pub fn in_pool(self, config: &PoolConfig) -> Self {
        match config.slow_statement {
            Some(threshold) => Self(Some(threshold)),
            None => self,
        }
    }

    /// Whether a statement that ran for `elapsed` is slow.
    pub(in crate::observe) fn includes(self, elapsed: Duration) -> bool {
        self.0.is_some_and(|threshold| elapsed >= threshold)
    }
}

/// Reads [`PoolConfig::slow_statement`](crate::config::PoolConfig::slow_statement).
impl From<Option<Duration>> for Slow {
    fn from(threshold: Option<Duration>) -> Self {
        Self(threshold)
    }
}
