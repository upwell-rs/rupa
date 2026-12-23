//! How far into a statement an error may show it, by the keywords it starts
//! with.
//!
//! MySQL and SQLite take a password or a key without quotes in some
//! statements, and new versions add more of them. So only statements on
//! tables, indexes, views and rows are shown, and any other by nothing but the
//! keywords it starts with.

use rupa_sql::script::{Grammar, Token, TokenKind};

/// The statements on rows, which are shown.
const ROWS: [&str; 8] = [
    "CALL", "DELETE", "INSERT", "REPLACE", "SELECT", "TRUNCATE", "UPDATE", "WITH",
];

/// What starts a statement on something a schema holds.
const VERBS: [&str; 4] = ["ALTER", "CREATE", "DROP", "RENAME"];

/// What may stand between one of [`VERBS`] and what it is on.
const MODIFIERS: [&str; 7] = [
    "FULLTEXT",
    "OR",
    "REPLACE",
    "SPATIAL",
    "TEMP",
    "TEMPORARY",
    "UNIQUE",
];

/// What one of [`VERBS`] is on if the statement is shown.
const OBJECTS: [&str; 4] = ["INDEX", "TABLE", "TABLES", "VIEW"];

/// The keywords any other statement may start with.
const KEYWORDS: [&str; 57] = [
    "ANALYZE",
    "ATTACH",
    "BEGIN",
    "CHANGE",
    "CHECK",
    "CHECKSUM",
    "CLONE",
    "COMMIT",
    "DATABASE",
    "DEALLOCATE",
    "DESCRIBE",
    "DETACH",
    "DO",
    "END",
    "EVENT",
    "EXECUTE",
    "EXPLAIN",
    "FLUSH",
    "FUNCTION",
    "GRANT",
    "HANDLER",
    "IMPORT",
    "INSTALL",
    "INSTANCE",
    "KILL",
    "LOAD",
    "LOCK",
    "LOGFILE",
    "MASTER",
    "OPTIMIZE",
    "PRAGMA",
    "PREPARE",
    "PROCEDURE",
    "PURGE",
    "REINDEX",
    "RELEASE",
    "REPAIR",
    "REPLICA",
    "REPLICATION",
    "RESET",
    "REVOKE",
    "ROLE",
    "ROLLBACK",
    "SAVEPOINT",
    "SCHEMA",
    "SERVER",
    "SET",
    "SHOW",
    "START",
    "STOP",
    "TABLESPACE",
    "TRANSACTION",
    "TRIGGER",
    "UNLOCK",
    "USER",
    "VACUUM",
    "VIRTUAL",
];

/// How far the statement is shown that a script is read into so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reach {
    /// All statements are, as PostgreSQL has every secret in quotes.
    Always,
    /// Nothing of it came yet.
    Start,
    /// One of [`VERBS`] came.
    Defining,
    /// It is one that is shown.
    Open,
    /// Only the keywords that come next are.
    Keywords,
    /// No more of it is.
    Closed,
}

impl Reach {
    pub(super) const fn new(grammar: Grammar) -> Self {
        match grammar {
            Grammar::Postgres => Self::Always,
            _ => Self::Start,
        }
    }

    /// Whether `token`, the next of the script, can be shown.
    pub(super) fn takes(&mut self, token: Token<'_>) -> bool {
        if *self == Self::Always {
            return true;
        }

        if matches!(token.kind(), TokenKind::Terminator | TokenKind::Delimiter) {
            *self = Self::Start;

            return true;
        }

        if token.is_significant() {
            *self = self.after(token);
        }

        *self != Self::Closed
    }

    /// How far the statement is shown from `token` on.
    fn after(self, token: Token<'_>) -> Self {
        let is_any = |words: &[&str]| {
            token.kind() == TokenKind::Word
                && words
                    .iter()
                    .any(|word| token.text().eq_ignore_ascii_case(word))
        };

        match self {
            _ if token.kind() == TokenKind::ExecutableComment => Self::Closed,
            Self::Always | Self::Open | Self::Closed => self,
            Self::Start if is_any(&ROWS) => Self::Open,
            Self::Start if is_any(&VERBS) => Self::Defining,
            Self::Defining if is_any(&MODIFIERS) => Self::Defining,
            Self::Defining if is_any(&OBJECTS) => Self::Open,
            _ if is_any(&KEYWORDS) => Self::Keywords,
            _ => Self::Closed,
        }
    }
}
