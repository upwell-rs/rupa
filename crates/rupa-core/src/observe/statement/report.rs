//! [`Report`]: whether a driver's statement is reported.

/// Whether a statement is reported. Its `now` (sync) and `awaited` (async)
/// observe the call that sends the statement, or only run it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Report {
    /// A statement of the application.
    Observed,
    /// A statement rupa sends on its own account, such as a migration's or
    /// an owed lock release, which is not reported.
    Unobserved,
}
