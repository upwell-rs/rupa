use rupa_sql::script::{Grammar, Script, Token, TokenKind};

use super::{ScriptError, ScriptRule, forbidden};

/// PostgreSQL has no client-side authorizer, so statement classes the runner
/// owns are refused lexically, assuming `standard_conforming_strings`.
/// Dollar-quoted bodies are opaque: what they execute is the author's trust
/// boundary, guarded by the session's transaction and lock checks.
///
/// The migration session checks that setting is on when it starts, so
/// nothing may change it afterwards: `standard_conforming_strings` after a
/// `SET` or `RESET` anywhere in a statement is refused (`SET LOCAL` and
/// `ALTER … SET` included; session `SET`, `RESET` and `set_config` are
/// refused anyway), and so is `UPDATE pg_settings`, which sets any setting
/// it names in a string. Turning it off would make the server read
/// backslashes in `'…'` as escapes while this grammar does not.
/// `backslash_quote` and `escape_string_warning` never change where a
/// string ends.
///
/// Returns the validated script, whose statements the caller can then split.
pub(super) fn script(sql: &str) -> Result<Script<'_>, ScriptError> {
    let mut statement = Statement::default();

    Script::parse_with(sql, Grammar::Postgres, |token| statement.token(token))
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

/// How far the tokens just scanned spell a `U&` prefix, each part directly
/// after the previous one: the grammar reads `U&"…"` as the word `U`, `&` and
/// a quoted identifier it never decodes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Unicode {
    #[default]
    None,
    /// The word `U` starting at `start`, ending at `end`.
    Letter { start: usize, end: usize },
    /// `U&` starting at `start`, ending at `end`.
    Ampersand { start: usize, end: usize },
}

/// Classification state for the statement being scanned.
#[derive(Debug, Default)]
struct Statement {
    leading: Leading,
    start: usize,
    words: usize,
    after_begin: bool,
    /// Whether `SET` or `RESET` appeared earlier in the statement.
    set: bool,
    /// Whether `UPDATE` appeared earlier in the statement.
    update: bool,
    unicode: Unicode,
}

impl Statement {
    fn token(&mut self, token: &Token<'_>) -> Result<(), ScriptError> {
        self.unicode = match (self.unicode, token.kind()) {
            (Unicode::Ampersand { start, end }, TokenKind::QuotedIdentifier)
                if end == token.at() =>
            {
                return Err(forbidden(ScriptRule::UnicodeIdentifier, start));
            }
            (Unicode::Letter { start, end }, TokenKind::Other)
                if end == token.at() && token.text() == "&" =>
            {
                Unicode::Ampersand {
                    start,
                    end: token.range().end,
                }
            }
            (_, TokenKind::Word) if token.text().eq_ignore_ascii_case("u") => Unicode::Letter {
                start: token.at(),
                end: token.range().end,
            },
            _ => Unicode::None,
        };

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

        if (self.set && lower == "standard_conforming_strings")
            || (self.update && lower == "pg_settings")
        {
            return Err(forbidden(ScriptRule::SessionState, at));
        }

        self.set |= matches!(keyword, "set" | "reset");
        self.update |= keyword == "update";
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
