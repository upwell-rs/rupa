//! The one place observations read the clock, so a test can count the reads.

use std::time::Instant;

#[cfg(test)]
thread_local! {
    /// How often this thread read the clock.
    pub(super) static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The current time.
pub(super) fn read() -> Instant {
    #[cfg(test)]
    READS.set(READS.get() + 1);

    Instant::now()
}
