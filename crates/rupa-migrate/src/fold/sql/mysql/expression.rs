//! What a MySQL expression names.

use rupa_sql::script::{Backslash, Grammar, Token, TokenKind};

use crate::fold::expression::significant;

/// Every name in the expression `text` that may be a column's, in order. Which
/// keywords may be depends on the server, so all are among them.
pub(in crate::fold::sql) fn columns(text: &str) -> Vec<String> {
    let tokens = significant(text, Grammar::MySql(Backslash::Literal));
    let text = |at: Option<usize>| at.and_then(|at| tokens.get(at)).map_or("", Token::text);

    (0..tokens.len())
        .filter(|&at| !matches!(text(Some(at + 1)), "(" | "."))
        .filter(|&at| !text(at.checked_sub(1)).eq_ignore_ascii_case("as"))
        .filter_map(|at| match tokens[at].kind() {
            TokenKind::Word => Some(tokens[at].text().to_owned()),
            TokenKind::QuotedIdentifier => Some(tokens[at].unquoted()?.replace("``", "`")),
            _ => None,
        })
        .collect()
}
