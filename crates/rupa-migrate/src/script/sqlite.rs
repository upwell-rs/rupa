//! What a SQLite script may hold, and its statements.

use rupa_sql::script::{Grammar, Script, Token, TokenKind, Tokens};

use super::{ScriptError, ScriptRule, forbidden};

/// The words after which SQLite takes a string for the name of a table, a
/// view, an index or a trigger, or for a new name of one. A statement that
/// only uses a table may name it in other places, where the authorizer sees it.
const BEFORE_NAMES: [&str; 6] = ["EXISTS", "INDEX", "TABLE", "TO", "TRIGGER", "VIEW"];

/// SQLite statements are authorized natively, so besides the lexical grammar
/// only reserved names are checked here: the authorizer sees the table an
/// `ALTER TABLE .. RENAME TO` renames but not its new name, so a rename to a
/// `_rupa_` name would otherwise only be caught when the attempt completes.
pub(super) fn validate(sql: &str) -> Result<(), ScriptError> {
    let mut names = Names::default();

    Tokens::new(sql, Grammar::Sqlite).try_for_each(|token| names.token(&token?))
}

/// The statements of `sql`, checked as [`validate`] does.
pub(super) fn script(sql: &str) -> Result<Script<'_>, ScriptError> {
    let mut names = Names::default();

    Script::parse_with(sql, Grammar::Sqlite, |token| names.token(token))
}

/// The names of a script, token by token.
#[derive(Debug, Default)]
struct Names {
    /// Whether a string that comes next is one.
    come_next: bool,
}

impl Names {
    /// Refuses a reserved name. Words, quoted identifiers and strings that can
    /// only be names are checked; any other string is data.
    fn token(&mut self, token: &Token<'_>) -> Result<(), ScriptError> {
        let text = token.text();
        let name = match token.kind() {
            TokenKind::Word => text,
            TokenKind::QuotedIdentifier => token.unquoted().expect("a quoted identifier"),
            TokenKind::StringLiteral if self.come_next => &text[1..text.len() - 1],
            TokenKind::Space | TokenKind::Comment => return Ok(()),
            _ => "",
        };

        if super::reserved(name) {
            return Err(forbidden(ScriptRule::ReservedName, token.at()));
        }

        self.come_next = text == "."
            || BEFORE_NAMES
                .iter()
                .any(|word| text.eq_ignore_ascii_case(word));

        Ok(())
    }
}
