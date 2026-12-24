//! Why a script cannot be tokenized or split.

/// Why a script was refused before any of it was sent. Offsets are bytes
/// into the script.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
#[must_use]
pub enum SplitError {
    /// A quote, comment or dollar-quoted body is never closed.
    #[error("unterminated SQL quote or comment at byte {0}")]
    Unterminated(usize),
    /// A MySQL quoted text ends at a different byte with and without
    /// `NO_BACKSLASH_ESCAPES`, and the session's mode is unknown.
    #[error(
        "the quoted text at byte {0} ends differently with and without NO_BACKSLASH_ESCAPES; \
         double the quote (`''`) instead of escaping it with a backslash"
    )]
    AmbiguousEscape(usize),
    /// A MySQL `BEGIN … END` or flow-control body continues past a `;`; the
    /// statement at this offset can only be its continuation.
    #[error(
        "a BEGIN ... END or flow-control body continues past `;` (byte {0}); \
         put `DELIMITER` lines around the statement that defines it"
    )]
    CompoundStatement(usize),
    /// A PostgreSQL `BEGIN ATOMIC` body, whose statements end in `;`.
    #[error("BEGIN ATOMIC body at byte {0} cannot be split; use a dollar-quoted body")]
    AtomicBody(usize),
    /// A MySQL `DELIMITER` line without exactly one usable delimiter.
    #[error(
        "malformed DELIMITER line at byte {0}: it takes one delimiter without quotes, \
         backslashes or comment openers, alone on its line"
    )]
    Delimiter(usize),
    /// A MySQL executable comment holding the statement terminator or
    /// another comment opener.
    #[error("the executable comment at byte {0} holds a statement terminator or a nested comment")]
    Executable(usize),
    /// A backslash outside quotes, which the database's command-line client
    /// would read as a command.
    #[error("client command at byte {0} is not SQL")]
    ClientCommand(usize),
    /// A SQLite `CREATE TRIGGER`, whose `BEGIN … END` body holds unquoted
    /// `;` that only SQLite's parser can tell from terminators.
    #[error(
        "the SQLite trigger at byte {0} cannot be split into statements; \
         run its script with the driver's native batch execution"
    )]
    Trigger(usize),
}

impl SplitError {
    /// The byte of the script it is at.
    pub const fn at(&self) -> usize {
        match self {
            Self::Unterminated(at)
            | Self::AmbiguousEscape(at)
            | Self::CompoundStatement(at)
            | Self::AtomicBody(at)
            | Self::Delimiter(at)
            | Self::Executable(at)
            | Self::ClientCommand(at)
            | Self::Trigger(at) => *at,
        }
    }
}
