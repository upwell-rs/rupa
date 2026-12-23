//! What a PostgreSQL expression names besides columns: relations, functions,
//! types and schemas.

use rupa_sql::script::{Grammar, Token, TokenKind};

use crate::fold::expression::{self, is_any, is_column, name, significant};
use crate::fold::sql::postgres;

/// Functions that take the name of a sequence in a string.
const OF_SEQUENCES: [&str; 3] = ["nextval", "currval", "setval"];

/// How the types start that a string with a name is cast to, as `regclass`.
const REGISTERED: &str = "reg";

/// Whether the PostgreSQL expression `text` names something other than a
/// column `name`: a function, a type, a schema or a relation.
pub(in crate::fold::sql) fn mentions(text: &str, name: &str) -> bool {
    let tokens = significant(text, Grammar::Postgres);

    tokens.iter().enumerate().any(|(at, token)| {
        if token.kind() == TokenKind::StringLiteral {
            return is_name(&tokens, at)
                && parts(token.text()).any(|part| part.eq_ignore_ascii_case(name));
        }

        !is_column(&tokens, at) && expression::name(token).is_some_and(|own| own == name)
    })
}

/// Whether the string at `at` is taken for the name of something: it is cast to
/// a type for one, or an argument of a function that takes one.
fn is_name(tokens: &[Token<'_>], at: usize) -> bool {
    let text = |at: Option<usize>| at.and_then(|at| tokens.get(at)).map_or("", Token::text);
    let after = |count: usize| text(Some(at + count));
    let mut depth = 0_usize;
    let open = (0..at).rev().find(|&at| {
        match text(Some(at)) {
            "(" if depth == 0 => return true,
            "(" => depth -= 1,
            ")" => depth += 1,
            _ => {}
        }

        false
    });
    let function = open
        .and_then(|open| tokens.get(open.checked_sub(1)?))
        .and_then(name);

    is_registered(text(at.checked_sub(1)))
        || (is_any(after(1), &["as"]) && is_registered(after(2)))
        || (after(1) == ":" && is_registered(after(3)))
        || function.is_some_and(|function| takes_names(&function))
}

/// Whether `ty` is a type whose values are names of things.
pub(in crate::fold::sql) fn is_registered(ty: &str) -> bool {
    ty.get(..REGISTERED.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(REGISTERED))
}

/// Whether a string given to `function` may be the name of something: a
/// function that isn't one of PostgreSQL's own may take anything.
pub(in crate::fold::sql) fn takes_names(function: &str) -> bool {
    is_any(function, &OF_SEQUENCES)
        || function.starts_with(postgres::OWN)
        || !postgres::is_known_call(function)
}

/// The parts of the name a string may hold, as in `'app."Users"'`.
pub(in crate::fold::sql) fn parts(text: &str) -> impl Iterator<Item = &str> {
    text.split(['\'', '"', '.']).map(str::trim)
}

/// The names in the PostgreSQL expression `text` that parentheses follow,
/// apart from those of types.
pub(in crate::fold::sql) fn calls(text: &str) -> Vec<String> {
    let tokens = significant(text, Grammar::Postgres);
    let text = |at: Option<usize>| at.and_then(|at| tokens.get(at)).map_or("", Token::text);

    (0..tokens.len())
        .filter(|&at| text(Some(at + 1)) == "(")
        .filter(|&at| !is_any(text(at.checked_sub(1)), &[":", "as"]))
        .filter_map(|at| name(&tokens[at]))
        .collect()
}

#[cfg(test)]
mod tests;
