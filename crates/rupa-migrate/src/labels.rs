//! The labels of MySQL's `ENUM` and `SET`, which it reports only inside the
//! type: `enum('new','it''s')`.

use crate::EnumColumnKind;

/// The labels of an `ENUM` or `SET` type, read from its declaration.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Labelled<'d> {
    pub(crate) kind: EnumColumnKind,
    pub(crate) labels: Vec<String>,
    /// The declaration after the labels.
    pub(crate) rest: &'d str,
}

/// Whether `declared` is an `ENUM` or a `SET`, and what follows the opening
/// parenthesis; `None` if it is neither.
pub(crate) fn kind(declared: &str) -> Option<(EnumColumnKind, &str)> {
    let (name, rest) = declared.split_once('(')?;
    let name = name.trim_end();

    [EnumColumnKind::Enum, EnumColumnKind::Set]
        .into_iter()
        .find(|kind| name.eq_ignore_ascii_case(kind.keyword()))
        .map(|kind| (kind, rest))
}

/// The `ENUM` or `SET` type `declared` starts with; `None` if it is neither
/// or can't be read.
pub(crate) fn parse(declared: &str) -> Option<Labelled<'_>> {
    let (kind, mut rest) = kind(declared)?;
    let mut labels = Vec::new();

    loop {
        let (label, after) = literal(rest.trim_ascii_start())?;
        let after = after.trim_ascii_start();

        labels.push(label);

        if let Some(rest) = after.strip_prefix(')') {
            return Some(Labelled { kind, labels, rest });
        }

        rest = after.strip_prefix(',')?;
    }
}

/// The text of the string literal `input` starts with, and what follows it.
/// The server doubles a quote and escapes a backslash, NUL and line breaks,
/// whatever the session's `sql_mode`.
pub(crate) fn literal(input: &str) -> Option<(String, &str)> {
    let mut text = String::new();
    let mut characters = input.strip_prefix('\'')?.chars();

    loop {
        match characters.next()? {
            '\'' => match characters.as_str().strip_prefix('\'') {
                Some(rest) => {
                    text.push('\'');
                    characters = rest.chars();
                }
                None => return Some((text, characters.as_str())),
            },
            '\\' => text.push(match characters.next()? {
                '0' => '\0',
                'n' => '\n',
                'r' => '\r',
                escaped => escaped,
            }),
            character => text.push(character),
        }
    }
}
