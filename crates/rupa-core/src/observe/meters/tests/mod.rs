//! Metrics, seen by a small recorder.

mod capture;
#[cfg(all(feature = "r2d2", feature = "deadpool"))]
mod pools;
mod statements;
mod work;
