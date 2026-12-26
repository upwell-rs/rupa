//! [`Report`]: how much of a driver's statement is reported.

/// How much of a statement is reported. Its `now` (sync) and `awaited`
/// (async) observe the call that sends the statement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Report {
    /// Everything that may be reported.
    Observed,
    /// Everything but its text: a statement of a migration. It never counts as
    /// slow, as a pool's threshold is about the application's statements.
    WithoutText,
}
