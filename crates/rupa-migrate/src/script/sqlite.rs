use rupa_sql::script::{Grammar, Tokens};

use super::ScriptError;

/// SQLite statements are authorized natively, so only the lexical grammar is checked.
pub(super) fn validate(sql: &str) -> Result<(), ScriptError> {
    for token in Tokens::new(sql, Grammar::Sqlite) {
        token?;
    }

    Ok(())
}
