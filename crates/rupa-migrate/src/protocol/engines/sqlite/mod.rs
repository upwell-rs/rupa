//! The SQLite migration session protocol. SQLite has no session locks, so a
//! runner claims the target durably in the journal's init row under a
//! `BEGIN IMMEDIATE` writer lock, and each body runs in its own immediate
//! transaction. User statements run under [`authorize`], installed through
//! the driver's `SqliteIo` (in `protocol::sync` or `protocol::asynchronous`).

mod claim;
mod completion;
mod coverage;
mod enums;
mod inspect;
mod parts;
mod recovery;
pub mod sql;
mod steps;

use std::time::Duration;

use rupa_sql::script::{Grammar, TokenKind, Tokens};

use crate::{Engine, Policy, StateError};

/// The policies SQLite sessions honour.
pub const POLICIES: &[Policy] = Engine::Sqlite.policies();

/// The dialect the engine's sessions speak: its journal records catalog
/// checksums on it, and compares history with them.
pub const DIALECT: rupa_core::DialectId = Engine::Sqlite.dialect();

/// Per-connection ownership and attempt state.
#[derive(Debug)]
pub struct State {
    owner: Option<String>,
    /// The connection's own `busy_timeout`, restored at release.
    busy_timeout: Option<i64>,
    attempt: Option<i64>,
    poisoned: bool,
    /// How long to wait for SQLite's writer lock.
    pub lock_timeout: Duration,
    /// How long to wait for the writer lock once the run owns the target,
    /// for each attempt and journal write; `None` keeps [`Self::lock_timeout`].
    pub lock_wait_timeout: Option<Duration>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            owner: None,
            busy_timeout: None,
            attempt: None,
            poisoned: false,
            lock_timeout: Duration::from_secs(5),
            lock_wait_timeout: None,
        }
    }
}

impl State {
    /// Whether a run left state on the connection: owned, mid-attempt or
    /// poisoned. Pools must discard such connections.
    pub fn is_active(&self) -> bool {
        self.owner.is_some() || self.attempt.is_some() || self.poisoned
    }

    /// Refuses a statement sent to the connection around a run rather than
    /// through its migration context: while a run owns the connection, or
    /// once a run poisoned it.
    pub fn outside_run(&self) -> Result<(), StateError> {
        if self.poisoned {
            Err(StateError::Poisoned)
        } else if self.owner.is_some() {
            Err(StateError::InRun)
        } else {
            Ok(())
        }
    }

    /// Whether user statements may run, apart from the open transaction.
    fn user_state(&self) -> Result<(), StateError> {
        if self.owner.is_none() {
            Err(StateError::NotOwner)
        } else if self.poisoned {
            Err(StateError::Poisoned)
        } else if self.attempt.is_none() {
            Err(StateError::NoAttempt)
        } else {
            Ok(())
        }
    }
}

/// Marks the session unusable after a run ended without returning.
pub fn abandon(state: &mut State) {
    state.poisoned = true;
}

/// SQLite authorizer action codes (`sqlite3.h`) the policy can allow.
pub mod action {
    /// `SQLITE_CREATE_INDEX`: index, table.
    pub const CREATE_INDEX: i32 = 1;
    /// `SQLITE_CREATE_TABLE`: table.
    pub const CREATE_TABLE: i32 = 2;
    /// `SQLITE_CREATE_TRIGGER`: trigger, table.
    pub const CREATE_TRIGGER: i32 = 7;
    /// `SQLITE_CREATE_VIEW`: view.
    pub const CREATE_VIEW: i32 = 8;
    /// `SQLITE_DELETE`: table.
    pub const DELETE: i32 = 9;
    /// `SQLITE_DROP_INDEX`: index, table.
    pub const DROP_INDEX: i32 = 10;
    /// `SQLITE_DROP_TABLE`: table.
    pub const DROP_TABLE: i32 = 11;
    /// `SQLITE_DROP_TRIGGER`: trigger, table.
    pub const DROP_TRIGGER: i32 = 16;
    /// `SQLITE_DROP_VIEW`: view.
    pub const DROP_VIEW: i32 = 17;
    /// `SQLITE_INSERT`: table.
    pub const INSERT: i32 = 18;
    /// `SQLITE_PRAGMA`: pragma, value.
    pub const PRAGMA: i32 = 19;
    /// `SQLITE_READ`: table, column.
    pub const READ: i32 = 20;
    /// `SQLITE_SELECT`.
    pub const SELECT: i32 = 21;
    /// `SQLITE_UPDATE`: table, column.
    pub const UPDATE: i32 = 23;
    /// `SQLITE_ALTER_TABLE`: database, table.
    pub const ALTER_TABLE: i32 = 26;
    /// `SQLITE_REINDEX`: index.
    pub const REINDEX: i32 = 27;
    /// `SQLITE_ANALYZE`: table.
    pub const ANALYZE: i32 = 28;
    /// `SQLITE_FUNCTION`: (none), function.
    pub const FUNCTION: i32 = 31;
    /// `SQLITE_RECURSIVE`.
    pub const RECURSIVE: i32 = 33;
}

/// Whether a user statement may perform authorizer action `code` with its
/// `first`/`second` arguments on `database`: only `main`, never a reserved
/// `_rupa_` object, no transaction control, attachment, pragma or extension
/// loading. Shared by every SQLite driver so they refuse the same statements.
///
/// The one pragma allowed is `quick_check` of a single user table in
/// `main`: SQLite runs it itself as `pragma_quick_check(<table>, 'main')`
/// when `ALTER TABLE .. ADD COLUMN` adds a `CHECK`, to test the rows already
/// there, and it only reads. Its bare form and an error limit (any argument
/// that starts like a number) check the whole database, `_rupa_` tables
/// included, and an unnamed or other database is never `main`, so all of
/// those are refused.
///
/// `ALTER TABLE` is the exception to the argument layout: SQLite passes its
/// database as `first` and the dropped column, if any, in the `database`
/// slot, so its namespace is checked from `first`.
pub fn authorize(
    code: i32,
    first: Option<&str>,
    second: Option<&str>,
    database: Option<&str>,
) -> bool {
    let open = |name: Option<&str>| name.is_some_and(|name| !crate::script::reserved(name));

    if code == action::ALTER_TABLE {
        return first == Some("main") && open(second);
    }

    if database == Some("temp") {
        return matches!(code, action::READ | action::UPDATE)
            && matches!(first, Some("sqlite_temp_master" | "sqlite_temp_schema"));
    }

    if database.is_some_and(|name| name != "main") {
        return false;
    }

    match code {
        action::CREATE_TABLE
        | action::DROP_TABLE
        | action::INSERT
        | action::DELETE
        | action::UPDATE
        | action::READ
        | action::ANALYZE
        | action::CREATE_VIEW
        | action::DROP_VIEW
        | action::REINDEX => open(first),
        action::CREATE_INDEX
        | action::DROP_INDEX
        | action::CREATE_TRIGGER
        | action::DROP_TRIGGER => open(first) && open(second),
        action::FUNCTION => second.is_some_and(|name| !name.eq_ignore_ascii_case("load_extension")),
        action::PRAGMA => {
            database == Some("main")
                && first.is_some_and(|name| name.eq_ignore_ascii_case("quick_check"))
                && second.is_some_and(|table| !error_limit(table))
                && open(second)
        }
        action::SELECT | action::RECURSIVE => true,
        _ => false,
    }
}

/// Whether a `quick_check` argument may be an error limit rather than a
/// table name: after surrounding spaces and an optional sign, anything that
/// starts with a digit or `.`.
///
/// The authorizer sees the argument's text, not its token: SQLite 3.54 reads
/// the numeric literal `1.5` (or `1e0`, `-1.5`, `0x1A`) as a limit and checks
/// the whole database, yet the string `'1.5'`, a table name, arrives as the
/// same `1.5`. SQLite versions differ in how they parse the argument, so
/// every number-like one is refused, and with it a table whose name starts
/// with a digit, such as `1abc`. `+` and `-a` are table names.
fn error_limit(argument: &str) -> bool {
    let number = argument.trim_matches(' ');
    let unsigned = number.strip_prefix(['+', '-']).unwrap_or(number);

    unsigned
        .bytes()
        .next()
        .is_some_and(|first| first.is_ascii_digit() || first == b'.')
}

/// Whether a SQLite driver error's code, the decimal extended result code its
/// [`SqlState`](crate::protocol::SqlState) reports, means another connection
/// holds the lock: `SQLITE_BUSY` (5) or `SQLITE_LOCKED` (6), in any extended
/// form such as `SQLITE_LOCKED_SHAREDCACHE`.
fn contended(code: Option<&str>) -> bool {
    code.and_then(|code| code.parse::<i32>().ok())
        .is_some_and(|code| matches!(code & 0xff, 5 | 6))
}

/// Whether the stored definition of a trigger or view names a reserved
/// `_rupa_` object. The authorizer sees only a trigger's name and table and a
/// view's name when they are created, and both run later without it, so
/// their bodies are scanned before the attempt commits. Words, quoted
/// identifiers and string literals are checked, since SQLite also reads a
/// string as an identifier (`UPDATE '_rupa_migrations' ...`); a definition
/// the lexer cannot read counts as reserved.
fn references_reserved(definition: &str) -> bool {
    Tokens::new(definition, Grammar::Sqlite).any(|token| {
        let Ok(token) = token else {
            return true;
        };
        let name = match token.kind() {
            TokenKind::Word => token.text(),
            TokenKind::QuotedIdentifier => token.unquoted().unwrap_or_default(),
            TokenKind::StringLiteral => token.text().trim_start_matches('\''),
            _ => return false,
        };

        crate::script::reserved(name)
    })
}

#[cfg(feature = "sync")]
steps::steps!(sync, [] []);
#[cfg(feature = "async")]
steps::steps!(asynchronous, [async] [.await]);

#[cfg(test)]
mod tests;
