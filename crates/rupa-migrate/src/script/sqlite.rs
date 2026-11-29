use rupa_sql::script::{Grammar, TokenKind, Tokens};

use super::{ScriptError, ScriptRule, forbidden};

/// SQLite statements are authorized natively, so besides the lexical grammar
/// only reserved names are checked here: the authorizer sees the table an
/// `ALTER TABLE .. RENAME TO` renames but not its new name, so a rename to a
/// `_rupa_` name would otherwise only be caught when the attempt completes.
/// Words and quoted identifiers are checked; string literals are data.
pub(super) fn validate(sql: &str) -> Result<(), ScriptError> {
    for token in Tokens::new(sql, Grammar::Sqlite) {
        let token = token?;
        let name = match token.kind() {
            TokenKind::Word => token.text(),
            TokenKind::QuotedIdentifier => token.unquoted().expect("a quoted identifier"),
            _ => continue,
        };

        if super::reserved(name) {
            return Err(forbidden(ScriptRule::ReservedName, token.at()));
        }
    }

    Ok(())
}
