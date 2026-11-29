use std::ops::Range;

use rupa_sql::script::{Grammar, Script, Token, TokenKind};

use super::{ScriptError, ScriptRule, forbidden};

/// PostgreSQL has no client-side authorizer, so statement classes the runner
/// owns are refused lexically, assuming `standard_conforming_strings`.
/// Dollar-quoted bodies are opaque: what they execute is the author's trust
/// boundary, guarded by the session's transaction and lock checks.
///
/// Returns the byte range of every statement holding more than whitespace and
/// comments, without its terminating semicolon.
pub(super) fn statements(sql: &str) -> Result<Vec<Range<usize>>, ScriptError> {
    let mut statement = Statement::default();
    let script = Script::parse_with(sql, Grammar::Postgres, |token| statement.token(token))?;

    Ok(script.ranges().collect())
}

/// The leading keyword of a statement whose meaning depends on later words.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Leading {
    #[default]
    Other,
    Set,
    Prepare,
    Copy,
}

/// Classification state for the statement being scanned.
#[derive(Debug, Default)]
struct Statement {
    leading: Leading,
    start: usize,
    words: usize,
    after_begin: bool,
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
            TokenKind::ClientCommand => {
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

        if lower == "set_config" {
            return Err(forbidden(ScriptRule::SessionState, at));
        }

        if lower.starts_with("pg_advisory") || lower.starts_with("pg_try_advisory") {
            return Err(forbidden(ScriptRule::AdvisoryLock, at));
        }

        if self.after_begin && keyword == "atomic" {
            return Err(forbidden(ScriptRule::AtomicBody, at));
        }

        self.after_begin = keyword == "begin";

        if self.words == 0 {
            self.start = at;
            self.leading = leading(keyword, at)?;
        } else {
            self.follow(keyword)?;
        }

        self.words += 1;

        Ok(())
    }

    fn follow(&self, keyword: &str) -> Result<(), ScriptError> {
        let rule = match self.leading {
            Leading::Set
                if self.words == 1
                    && !matches!(keyword, "local" | "constraints" | "transaction") =>
            {
                Some(ScriptRule::SessionState)
            }
            Leading::Prepare if self.words == 1 && keyword == "transaction" => {
                Some(ScriptRule::TransactionControl)
            }
            Leading::Copy if matches!(keyword, "stdin" | "stdout") => {
                Some(ScriptRule::ClientCommand)
            }
            _ => None,
        };

        match rule {
            Some(rule) => Err(forbidden(rule, self.start)),
            None => Ok(()),
        }
    }
}

fn leading(keyword: &str, at: usize) -> Result<Leading, ScriptError> {
    let rule = match keyword {
        "begin" | "start" | "commit" | "end" | "rollback" | "abort" | "savepoint" | "release" => {
            ScriptRule::TransactionControl
        }
        "reset" | "discard" | "listen" | "unlisten" => ScriptRule::SessionState,
        "set" => return Ok(Leading::Set),
        "prepare" => return Ok(Leading::Prepare),
        "copy" => return Ok(Leading::Copy),
        _ => return Ok(Leading::Other),
    };

    Err(forbidden(rule, at))
}
