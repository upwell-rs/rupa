//! What SQLite takes for a name in an expression, and the text it makes of one once a column or a table is renamed.

use rupa_sql::script::{Grammar, Token, TokenKind, Tokens};

/// The words that name nothing without quotes. SQLite takes any other keyword
/// for a name where no keyword can be.
const RESERVED: [&str; 58] = [
    "ADD",
    "ALL",
    "ALTER",
    "AND",
    "AS",
    "AUTOINCREMENT",
    "BETWEEN",
    "CASE",
    "CHECK",
    "COLLATE",
    "COMMIT",
    "CONSTRAINT",
    "CREATE",
    "DEFAULT",
    "DEFERRABLE",
    "DELETE",
    "DISTINCT",
    "DROP",
    "ELSE",
    "ESCAPE",
    "EXCEPT",
    "EXISTS",
    "FOREIGN",
    "FROM",
    "GROUP",
    "HAVING",
    "IN",
    "INDEX",
    "INSERT",
    "INTERSECT",
    "INTO",
    "IS",
    "ISNULL",
    "JOIN",
    "LIMIT",
    "NOT",
    "NOTHING",
    "NOTNULL",
    "NULL",
    "ON",
    "OR",
    "ORDER",
    "PRIMARY",
    "REFERENCES",
    "RETURNING",
    "SELECT",
    "SET",
    "TABLE",
    "THEN",
    "TO",
    "TRANSACTION",
    "UNION",
    "UNIQUE",
    "UPDATE",
    "USING",
    "VALUES",
    "WHEN",
    "WHERE",
];

/// Words that have a value of their own in an expression.
const VALUES: [&str; 3] = ["CURRENT_DATE", "CURRENT_TIME", "CURRENT_TIMESTAMP"];

/// Operators that are names where an expression has to start.
const PATTERNS: [&str; 4] = ["GLOB", "LIKE", "MATCH", "REGEXP"];

/// Words after which a name is that of a type or a collation.
const BEFORE_OTHERS: [&str; 2] = ["AS", "COLLATE"];

/// Whether `word` names nothing without quotes.
pub(super) fn is_reserved(word: &str) -> bool {
    is_any(word, &RESERVED)
}

/// Every name in the expression `text` that may be a column's, in order. One
/// in double quotes is a string if no column has it, so the caller compares
/// them with columns.
pub(super) fn columns(text: &str) -> Vec<String> {
    let tokens = significant(text);

    named(&tokens)
        .filter_map(|at| identifier(&tokens[at]))
        .collect()
}

/// The names in the expression `text` that are a string if no column has them.
#[cfg(feature = "schema")]
pub(super) fn quoted(text: &str) -> Vec<String> {
    let tokens = significant(text);

    named(&tokens)
        .filter(|&at| tokens[at].text().starts_with('"'))
        .filter_map(|at| identifier(&tokens[at]))
        .collect()
}

/// `text` with the column `from` renamed to `to`, which SQLite writes in
/// quotes where the old name had some or the new one needs them.
pub(super) fn renamed(text: &str, from: &str, to: &str) -> String {
    let tokens = significant(text);
    let own = named(&tokens)
        .map(|at| &tokens[at])
        .filter(|token| is(token, from));

    replaced(text, own, |token| {
        if token.kind() == TokenKind::Word && is_plain(to) {
            to.to_owned()
        } else {
            in_quotes(to)
        }
    })
}

/// `text` with the table `from`, where it stands before a column, renamed to
/// `to`.
pub(super) fn moved(text: &str, from: &str, to: &str) -> String {
    let tokens = significant(text);
    let own = tokens
        .windows(2)
        .filter(|pair| pair[1].text() == ".")
        .map(|pair| &pair[0])
        .filter(|token| is(token, from));

    replaced(text, own, |_| in_quotes(to))
}

/// `text` with what `write` makes of each of `tokens`, which are in order, in
/// its place.
fn replaced<'t>(
    text: &str,
    tokens: impl Iterator<Item = &'t Token<'t>>,
    write: impl Fn(&Token<'_>) -> String,
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;

    for token in tokens {
        out.push_str(&text[copied..token.at()]);
        out.push_str(&write(token));
        copied = token.range().end;
    }

    out.push_str(&text[copied..]);

    out
}

/// Whether `token` is the name `name`.
fn is(token: &Token<'_>, name: &str) -> bool {
    identifier(token).is_some_and(|own| own.eq_ignore_ascii_case(name))
}

fn in_quotes(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// The tokens of `text` without spaces and comments, up to one that can't be
/// read.
fn significant(text: &str) -> Vec<Token<'_>> {
    Tokens::new(text, Grammar::Sqlite)
        .map_while(Result::ok)
        .filter(Token::is_significant)
        .collect()
}

/// The name a word or a quoted identifier stands for.
fn identifier(token: &Token<'_>) -> Option<String> {
    let text = token.text();

    match token.kind() {
        TokenKind::Word => Some(text.to_owned()),
        TokenKind::QuotedIdentifier if text.starts_with('[') => token.unquoted().map(str::to_owned),
        TokenKind::QuotedIdentifier => {
            let quote = &text[..1];

            Some(token.unquoted()?.replace(&quote.repeat(2), quote))
        }
        _ => None,
    }
}

/// Where in `tokens` a name may be a column's.
fn named(tokens: &[Token<'_>]) -> impl Iterator<Item = usize> {
    let mut cases = 0_usize;

    (0..tokens.len()).filter(move |&at| {
        let word = (tokens[at].kind() == TokenKind::Word).then_some(tokens[at].text());
        let is = |keyword: &str| word.is_some_and(|word| word.eq_ignore_ascii_case(keyword));

        if is("CASE") {
            cases += 1;
        }

        if is("END") && cases > 0 && follows_operand(tokens, at) {
            cases -= 1;

            return false;
        }

        is_column(tokens, at)
    })
}

/// Whether the name at `at` can be a column's: neither a function's, a
/// table's before a dot, a type's, a collation's nor a keyword.
fn is_column(tokens: &[Token<'_>], at: usize) -> bool {
    let before = at.checked_sub(1).map(|at| &tokens[at]);
    let after = tokens.get(at + 1);
    let own = tokens[at].text();
    let blob = after.is_some_and(|after| {
        after.kind() == TokenKind::StringLiteral && after.at() == tokens[at].range().end
    });
    let other = before.is_some_and(|before| is_any(before.text(), &BEFORE_OTHERS));
    let keyword = tokens[at].kind() == TokenKind::Word
        && (blob
            || is_reserved(own)
            || is_any(own, &VALUES)
            || (is_any(own, &PATTERNS) && follows_operand(tokens, at)));

    matches!(
        tokens[at].kind(),
        TokenKind::Word | TokenKind::QuotedIdentifier
    ) && !after.is_some_and(|after| matches!(after.text(), "(" | "."))
        && !(other || keyword)
}

/// Whether the token at `at` comes after an operand, with a `NOT` between them
/// or not, so that it is an operator if it can be one.
fn follows_operand(tokens: &[Token<'_>], at: usize) -> bool {
    match &tokens[..at] {
        [.., operand, not] if is_any(not.text(), &["NOT"]) => completes(operand),
        [.., operand] => completes(operand),
        [] => false,
    }
}

/// Whether an expression can end in `token`, so that an operator follows it.
fn completes(token: &Token<'_>) -> bool {
    match token.kind() {
        TokenKind::Word => !is_reserved(token.text()) || is_any(token.text(), &["NULL"]),
        TokenKind::Other => {
            token.text() == ")" || token.text().starts_with(|c: char| c.is_ascii_digit())
        }
        _ => true,
    }
}

/// Whether `name` needs no quotes.
fn is_plain(name: &str) -> bool {
    let start = |c: char| c.is_ascii_alphabetic() || c == '_' || !c.is_ascii();

    name.starts_with(start)
        && name
            .chars()
            .all(|c| start(c) || c.is_ascii_digit() || c == '$')
        && !is_reserved(name)
        && !is_any(name, &VALUES)
}

fn is_any(word: &str, words: &[&str]) -> bool {
    words.iter().any(|own| own.eq_ignore_ascii_case(word))
}

#[cfg(test)]
mod tests;
