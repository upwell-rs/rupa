//! What a PostgreSQL expression names besides columns: relations, functions,
//! types and schemas.

use rupa_sql::script::{Grammar, Token, TokenKind};

use crate::fold::expression::{self, is_any, is_column, name, significant};
use crate::fold::sql::postgres;

/// Functions that take the name of a sequence in a string.
const OF_SEQUENCES: [&str; 3] = ["nextval", "currval", "setval"];

/// The types whose values are names of things.
const REGISTERED: [&str; 12] = [
    "regclass",
    "regcollation",
    "regconfig",
    "regdatabase",
    "regdictionary",
    "regnamespace",
    "regoper",
    "regoperator",
    "regproc",
    "regprocedure",
    "regrole",
    "regtype",
];

/// Functions that give one of their arguments, all of which are of one type.
const COMMON_TYPE: [&str; 3] = ["coalesce", "greatest", "least"];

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

/// The parts of the names that strings in the PostgreSQL expression `text` may
/// hold.
pub(in crate::fold::sql) fn strings(text: &str) -> Vec<String> {
    let tokens = significant(text, Grammar::Postgres);

    tokens
        .iter()
        .enumerate()
        .filter(|&(at, token)| token.kind() == TokenKind::StringLiteral && is_name(&tokens, at))
        .flat_map(|(_, token)| parts(token.text()))
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Whether the string at `at` is taken for the name of something: it is cast to
/// a type for one, an argument of a function that takes one, or one of several
/// values of the same type, of which one may be a name.
fn is_name(tokens: &[Token<'_>], at: usize) -> bool {
    let text = |at: Option<usize>| at.and_then(|at| tokens.get(at)).map_or("", Token::text);
    let is_string = |at: usize| tokens.get(at).map(Token::kind) == Some(TokenKind::StringLiteral);
    let named = |at: Option<usize>| at.and_then(|at| tokens.get(at)).and_then(name);
    let ty = |at: usize| {
        let own = text(Some(at)).eq_ignore_ascii_case(postgres::CATALOG);

        named(Some(at + if own { 2 } else { 0 }))
    };
    let mut start = at;
    let mut end = at + 1;

    while start > 0 && is_string(start - 1) {
        start -= 1;
    }

    while is_string(end) {
        end += 1;
    }

    if named(start.checked_sub(1)).is_some_and(|ty| is_registered(&ty)) {
        return true;
    }

    while text(start.checked_sub(1)) == "("
        && text(Some(end)) == ")"
        && named(start.checked_sub(2)).is_none_or(|word| postgres::is_syntax(&word))
    {
        start -= 1;
        end += 1;
    }

    if (text(Some(end)), text(Some(end + 1))) == (":", ":") {
        return ty(end + 2).is_some_and(|ty| is_registered(&ty));
    }

    if is_any(text(Some(end)), &["as"]) && ty(end + 1).is_some_and(|ty| is_registered(&ty)) {
        return true;
    }

    let call = opening(tokens, start, ("(", ")")).and_then(|open| open.checked_sub(1));
    let function = named(call);
    let own = call
        .and_then(|call| call.checked_sub(2))
        .is_some_and(|before| {
            text(Some(before + 1)) == "." && text(Some(before)) != postgres::CATALOG
        });
    let shares = is_any(text(start.checked_sub(1)), &["then", "else"])
        || opening(tokens, start, ("[", "]")).is_some()
        || function
            .as_deref()
            .is_some_and(|function| is_any(function, &COMMON_TYPE));

    function.is_some_and(|function| own || takes_names(&function))
        || shares && tokens.iter().filter_map(name).any(|ty| is_registered(&ty))
}

/// The bracket around the token at `at`, if one opens before it.
fn opening(tokens: &[Token<'_>], at: usize, (open, close): (&str, &str)) -> Option<usize> {
    let mut depth = 0_usize;

    (0..at).rev().find(|&at| {
        let text = tokens[at].text();

        if text == close {
            depth += 1;
        } else if text == open {
            if depth == 0 {
                return true;
            }

            depth -= 1;
        }

        false
    })
}

/// Whether `ty` is a type whose values are names of things.
fn is_registered(ty: &str) -> bool {
    REGISTERED.contains(&ty)
}

/// Whether a string given to `function` may be the name of something: a
/// function that isn't one of PostgreSQL's own may take anything.
fn takes_names(function: &str) -> bool {
    is_any(function, &OF_SEQUENCES)
        || function.starts_with(postgres::OWN)
        || !postgres::is_known_call(function)
}

/// The parts of the name a string may hold, as in `'app."Users"'`, `E'users'`
/// or `$$users$$`.
fn parts(text: &str) -> impl Iterator<Item = &str> {
    let text = text.trim_start_matches(['E', 'e']);
    let tag = text
        .strip_prefix('$')
        .and_then(|rest| rest.find('$'))
        .map_or(0, |end| end + 2);

    text.get(tag..text.len() - tag)
        .unwrap_or_default()
        .split(['\'', '"', '.'])
        .map(str::trim)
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
