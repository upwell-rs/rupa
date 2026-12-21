//! The parts of an index in the statement SQLite stores for it: its catalog
//! names an indexed column but says of an expression only that it is one.

use rupa_sql::script::{Grammar, SplitError, TokenKind, Tokens};

#[cfg(test)]
mod tests;

/// The key parts and the condition of a `CREATE INDEX`, as written.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Definition<'sql> {
    /// Each part without its sort order.
    pub(super) parts: Vec<&'sql str>,
    pub(super) predicate: Option<&'sql str>,
}

impl<'sql> Definition<'sql> {
    /// Reads `sql`, a statement SQLite has accepted.
    pub(super) fn parse(sql: &'sql str) -> Result<Self, SplitError> {
        let mut definition = Self {
            parts: Vec::new(),
            predicate: None,
        };
        let mut depth = 0_usize;
        let mut start = 0;
        let mut end = 0;
        let mut condition = None;
        let mut complete = false;

        for token in Tokens::new(sql, Grammar::Sqlite) {
            let token = token?;
            let range = token.range();

            match (token.kind(), token.text()) {
                (TokenKind::Space | TokenKind::Comment, _) => continue,
                _ if condition.is_some() => {}
                (TokenKind::Word, word) if depth == 0 && word.eq_ignore_ascii_case("WHERE") => {
                    condition = Some(range.end);
                }
                (TokenKind::Word, word) if depth == 1 && complete && is_order(word) => continue,
                (TokenKind::Other, "(") => {
                    depth += 1;

                    if depth == 1 {
                        start = range.end;
                    }
                }
                (TokenKind::Other, ")") => {
                    depth = depth.saturating_sub(1);

                    if depth == 0 {
                        definition.parts.push(sql[start..end].trim());
                    }
                }
                (TokenKind::Other, ",") if depth == 1 => {
                    definition.parts.push(sql[start..end].trim());
                    start = range.end;
                }
                _ => {}
            }

            end = range.end;
            complete = completes(token.kind(), token.text(), complete);
        }

        definition.predicate = condition.map(|start| sql[start..end].trim());

        Ok(definition)
    }
}

/// Whether an expression can end in the token, which follows a `complete` one
/// or an operator. SQLite also takes the names of its pattern operators for
/// columns, where no operator can be.
fn completes(kind: TokenKind, text: &str, complete: bool) -> bool {
    const PATTERNS: [&str; 4] = ["LIKE", "GLOB", "REGEXP", "MATCH"];
    const OPERATORS: [&str; 13] = [
        "AND", "OR", "NOT", "IS", "IN", "BETWEEN", "FROM", "COLLATE", "ESCAPE", "CASE", "WHEN",
        "THEN", "ELSE",
    ];
    let is_one_of = |words: &[&str]| words.iter().any(|word| text.eq_ignore_ascii_case(word));

    match kind {
        TokenKind::Word if is_one_of(&PATTERNS) => !complete,
        TokenKind::Word => !is_one_of(&OPERATORS),
        TokenKind::Other => {
            text == ")" || text == "." || text.starts_with(|first: char| first.is_ascii_digit())
        }
        _ => true,
    }
}

/// Whether `word` is a sort order where it follows a complete expression.
/// Elsewhere it is a column's name.
fn is_order(word: &str) -> bool {
    word.eq_ignore_ascii_case("ASC") || word.eq_ignore_ascii_case("DESC")
}
