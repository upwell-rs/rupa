//! Observations as metrics, through the recorder the application installed
//! with the `metrics` crate. Without one, nothing is recorded.
//!
//! [`count`] sees each event once, beside whatever `tracing` or `log` make of
//! it. A label only has values this module knows when it is built, and every
//! combination of them is a `static` key: no label can hold what a program
//! or database made up, and counting allocates nothing.

mod count;
mod key;
mod names;
mod outcome;

pub(super) use count::count;

#[cfg(all(test, feature = "sync", feature = "async"))]
mod tests;
