use rupa_sql::script::{Backslash, Grammar, Script, Token, TokenKind};

use super::{ScriptError, ScriptRule, forbidden};

/// MySQL has no client-side authorizer, so statement classes the runner owns
/// are refused lexically, assuming `NO_BACKSLASH_ESCAPES`, which the migration
/// session sets. Executable comments, `DELIMITER` lines and `BEGIN … END`
/// compound statements are refused instead of guessed at, so every top-level
/// semicolon ends a statement.
///
/// Prepared statements run text built at run time, so `PREPARE` is refused
/// wherever it appears unquoted (a single-statement routine body may hold
/// one), and `EXECUTE` and `DEALLOCATE` as statements. `sql_mode` after a
/// `SET` anywhere in a statement is refused too: turning backslash escapes
/// back on would make the server and this grammar read strings differently.
///
/// Returns the validated script, whose statements the caller can then split.
pub(super) fn script(sql: &str) -> Result<Script<'_>, ScriptError> {
    let mut statement = Statement::default();
    let grammar = Grammar::MySql(Backslash::Literal);

    Script::parse_with(sql, grammar, |token| statement.token(token))
}

/// The leading keyword of a statement whose meaning depends on later words.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Leading {
    #[default]
    Other,
    Load,
}

/// Classification state for the statement being scanned.
#[derive(Debug, Default)]
struct Statement {
    leading: Leading,
    start: usize,
    words: usize,
    set: bool,
}

impl Statement {
    fn token(&mut self, token: &Token<'_>) -> Result<(), ScriptError> {
        match token.kind() {
            TokenKind::Terminator => *self = Self::default(),
            TokenKind::Word => self.word(token.text(), token.at(), false)?,
            TokenKind::QuotedIdentifier => {
                let name = token.unquoted().expect("a quoted identifier");

                self.word(name, token.at(), true)?;
            }
            TokenKind::ExecutableComment => {
                return Err(forbidden(ScriptRule::ExecutableComment, token.at()));
            }
            TokenKind::ClientCommand | TokenKind::Delimiter => {
                return Err(forbidden(ScriptRule::ClientCommand, token.at()));
            }
            _ => {}
        }

        Ok(())
    }

    fn word(&mut self, word: &str, at: usize, quoted: bool) -> Result<(), ScriptError> {
        let lower = word.to_ascii_lowercase();
        let keyword = if quoted { "" } else { lower.as_str() };

        if lower.starts_with("_rupa_") {
            return Err(forbidden(ScriptRule::ReservedName, at));
        }

        if matches!(
            lower.as_str(),
            "get_lock" | "release_lock" | "release_all_locks"
        ) {
            return Err(forbidden(ScriptRule::AdvisoryLock, at));
        }

        if keyword == "prepare" {
            return Err(forbidden(ScriptRule::PreparedStatement, at));
        }

        if self.set && lower == "sql_mode" {
            return Err(forbidden(ScriptRule::SessionState, at));
        }

        self.set |= keyword == "set";

        if self.words == 0 {
            self.start = at;
            self.leading = leading(keyword, at)?;
        } else if keyword == "begin" {
            return Err(forbidden(ScriptRule::CompoundStatement, at));
        } else if self.leading == Leading::Load && keyword == "local" {
            return Err(forbidden(ScriptRule::ClientCommand, self.start));
        }

        self.words += 1;

        Ok(())
    }
}

fn leading(keyword: &str, at: usize) -> Result<Leading, ScriptError> {
    let rule = match keyword {
        "begin" | "start" | "commit" | "rollback" | "savepoint" | "release" | "xa" | "lock"
        | "unlock" => ScriptRule::TransactionControl,
        "set" | "use" | "reset" => ScriptRule::SessionState,
        "delimiter" | "source" => ScriptRule::ClientCommand,
        "execute" | "deallocate" => ScriptRule::PreparedStatement,
        "load" => return Ok(Leading::Load),
        _ => return Ok(Leading::Other),
    };

    Err(forbidden(rule, at))
}
