//! Observations as metrics, through the recorder the application installed
//! with the `metrics` crate. Without one, nothing is recorded.
//!
//! [`count`] sees each event once, beside whatever `tracing` or `log` make of
//! it. A label rupa sets only has values this module knows when it is built,
//! and every combination of them is a `static` key: none of these labels can
//! hold what a program or database made up, and counting allocates nothing. A
//! recorder may add labels of its own, such as the fields of the entered spans.

mod count;
mod key;
mod names;
mod outcome;

pub(super) use count::count;

#[cfg(all(test, feature = "sync", feature = "async"))]
mod tests;
