//! Why a migration script is refused: [`ScriptError`] and the [`ScriptRule`]
//! a statement breaks.

use std::fmt;

use rupa_core::dialect::DialectId;
use rupa_sql::script::SplitError;

/// Why a migration script was refused before any of it was dispatched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
#[must_use]
pub enum ScriptError {
    /// A quote, comment or dollar-quoted body is never closed.
    #[error("unterminated SQL quote or comment at byte {0}")]
    Unterminated(usize),
    /// A statement the migration surface refuses, starting at byte `at`.
    #[error("{rule} at byte {at}")]
    Forbidden {
        /// The refused statement class.
        rule: ScriptRule,
        /// Byte offset of the offending statement or token.
        at: usize,
    },
    /// The session's dialect has no migration script grammar yet.
    #[error("migration scripts are not supported on dialect {0:?}")]
    Dialect(DialectId),
    /// Another lexical refusal of the shared script grammar.
    #[error(transparent)]
    Split(SplitError),
}

#[cfg(feature = "schema")]
impl ScriptError {
    /// The byte of the script it is at.
    pub(crate) const fn at(&self) -> Option<usize> {
        match self {
            Self::Unterminated(at) | Self::Forbidden { at, .. } => Some(*at),
            Self::Split(error) => Some(error.at()),
            Self::Dialect(_) => None,
        }
    }
}

/// A statement class migration scripts and raw queries must not contain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ScriptRule {
    /// `BEGIN`, `COMMIT`, `ROLLBACK`, savepoints, prepared and XA transactions
    /// and MySQL `LOCK`/`UNLOCK TABLES`.
    TransactionControl,
    /// Session-level `SET`, `set_config`, `RESET`, `DISCARD`, `LISTEN` and
    /// `UNLISTEN`; on MySQL every `SET` and `USE`. On PostgreSQL also any
    /// change to `standard_conforming_strings` (`SET LOCAL` and `ALTER … SET`
    /// included) and `UPDATE pg_settings`.
    SessionState,
    /// Client commands such as psql backslash commands, `COPY` from stdin and
    /// the MySQL client's `DELIMITER`, `SOURCE` and `LOAD DATA LOCAL`.
    ClientCommand,
    /// Advisory or named lock functions, which could release the runner's exclusion.
    AdvisoryLock,
    /// Names reserved for migration metadata (`_rupa_` prefix).
    ReservedName,
    /// `BEGIN ATOMIC` bodies, whose statement boundaries the lexer cannot know.
    AtomicBody,
    /// MySQL `BEGIN … END` compound statements, whose boundaries the lexer cannot know.
    CompoundStatement,
    /// MySQL executable comments (`/*! … */`), which run SQL the grammar cannot check.
    ExecutableComment,
    /// MySQL `PREPARE`, `EXECUTE` and `DEALLOCATE PREPARE`, which run
    /// statement text built at run time that the grammar cannot check.
    PreparedStatement,
    /// PostgreSQL `U&"…"` identifiers, whose escapes could spell a reserved
    /// or lock function name the grammar's checks never see.
    UnicodeIdentifier,
}

impl fmt::Display for ScriptRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TransactionControl => "transaction control is owned by the migration runner",
            Self::SessionState => "session state changes are not allowed in migrations",
            Self::ClientCommand => "client commands are not SQL",
            Self::AdvisoryLock => "advisory locks are owned by the migration runner",
            Self::ReservedName => "names starting with _rupa_ are reserved",
            Self::AtomicBody => "BEGIN ATOMIC bodies are unsupported; use a dollar-quoted body",
            Self::CompoundStatement => {
                "BEGIN ... END compound statements are unsupported; use single-statement routines"
            }
            Self::ExecutableComment => "executable comments are not allowed in migrations",
            Self::PreparedStatement => "prepared statement text is opaque to the migration grammar",
            Self::UnicodeIdentifier => {
                "U& identifiers are not allowed in migrations; write the name"
            }
        })
    }
}

/// Lexical refusals keep the migration surface's own vocabulary.
impl From<SplitError> for ScriptError {
    fn from(e: SplitError) -> Self {
        match e {
            SplitError::Unterminated(at) => Self::Unterminated(at),
            SplitError::CompoundStatement(at) => forbidden(ScriptRule::CompoundStatement, at),
            SplitError::AtomicBody(at) => forbidden(ScriptRule::AtomicBody, at),
            SplitError::Delimiter(at) | SplitError::ClientCommand(at) => {
                forbidden(ScriptRule::ClientCommand, at)
            }
            SplitError::Executable(at) => forbidden(ScriptRule::ExecutableComment, at),
            other => Self::Split(other),
        }
    }
}

pub(super) fn forbidden(rule: ScriptRule, at: usize) -> ScriptError {
    ScriptError::Forbidden { rule, at }
}
