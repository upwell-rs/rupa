//! Where a SQLite trigger ends, whose body holds `;`.

use super::{SplitError, Token, TokenKind};

/// Words that may stand before the `CREATE` of a trigger.
const EXPLAIN: [&str; 3] = ["explain", "query", "plan"];

/// How much of a `CREATE TRIGGER` a statement of SQLite is so far.
///
/// Each statement of a trigger's body ends in `;`, and none can start with
/// `END`. So the one `END` right after a `;` is that of the body, while that
/// of a `CASE` never is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Trigger {
    /// Nothing that tells yet.
    Start,
    /// `CREATE`, `CREATE TEMP` or `CREATE TEMPORARY`.
    Create,
    /// Another statement.
    Other,
    /// A trigger, from the byte its `TRIGGER` is at.
    Open(usize),
    /// A trigger right after a `;` in it.
    Between(usize),
    /// A trigger after the `END` of its body.
    Closed(usize),
}

impl Trigger {
    /// What the statement is with `token`, which is no space or comment.
    pub(super) fn after(self, token: &Token<'_>) -> Self {
        let is = |words: &[&str]| {
            token.kind == TokenKind::Word
                && words
                    .iter()
                    .any(|word| token.text.eq_ignore_ascii_case(word))
        };

        match self {
            Self::Start if is(&EXPLAIN) => Self::Start,
            Self::Start if is(&["create"]) => Self::Create,
            Self::Create if is(&["temp", "temporary"]) => Self::Create,
            Self::Create if is(&["trigger"]) => Self::Open(token.at),
            Self::Start | Self::Create | Self::Other => Self::Other,
            Self::Open(at) | Self::Between(at) if token.kind == TokenKind::Terminator => {
                Self::Between(at)
            }
            Self::Between(at) if is(&["end"]) => Self::Closed(at),
            Self::Closed(at) if token.kind == TokenKind::Terminator => Self::Closed(at),
            Self::Open(at) | Self::Between(at) | Self::Closed(at) => Self::Open(at),
        }
    }

    /// Whether a `;` belongs to the body.
    pub(super) const fn is_open(self) -> bool {
        matches!(self, Self::Open(_) | Self::Between(_))
    }

    /// Refuses a trigger the script ends in.
    pub(super) const fn finish(self) -> Result<(), SplitError> {
        match self {
            Self::Open(at) | Self::Between(at) => Err(SplitError::Trigger(at)),
            _ => Ok(()),
        }
    }
}
