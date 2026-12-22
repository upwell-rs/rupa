use rupa_sql::script::{Grammar, Script, Token, TokenKind, Tokens};

use super::{ScriptError, ScriptRule, forbidden};

/// SQLite statements are authorized natively, so besides the lexical grammar
/// only reserved names are checked here: the authorizer sees the table an
/// `ALTER TABLE .. RENAME TO` renames but not its new name, so a rename to a
/// `_rupa_` name would otherwise only be caught when the attempt completes.
pub(super) fn validate(sql: &str) -> Result<(), ScriptError> {
    Tokens::new(sql, Grammar::Sqlite).try_for_each(|token| named(&token?))
}

/// The statements of `sql`, checked as [`validate`] does.
pub(super) fn script(sql: &str) -> Result<Script<'_>, ScriptError> {
    Script::parse_with(sql, Grammar::Sqlite, named)
}

/// Refuses a reserved name. Words and quoted identifiers are checked; string
/// literals are data.
fn named(token: &Token<'_>) -> Result<(), ScriptError> {
    let name = match token.kind() {
        TokenKind::Word => token.text(),
        TokenKind::QuotedIdentifier => token.unquoted().expect("a quoted identifier"),
        _ => return Ok(()),
    };

    if super::reserved(name) {
        return Err(forbidden(ScriptRule::ReservedName, token.at()));
    }

    Ok(())
}
