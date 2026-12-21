//! The labels of MySQL's `ENUM` and `SET`, which it reports only inside the
//! type: `enum('new','it\'s')`.

use crate::DatabaseColumnType;

/// The `ENUM` or `SET` type `declared` is; `None` if it is neither or can't
/// be read.
pub(super) fn parse(declared: &str) -> Option<DatabaseColumnType> {
    let (name, rest) = declared.split_once('(')?;
    let name = name.trim_end();
    let labels = rest.strip_suffix(')')?;

    if name.eq_ignore_ascii_case("enum") {
        Some(DatabaseColumnType::Enum(quoted(labels)?))
    } else if name.eq_ignore_ascii_case("set") {
        Some(DatabaseColumnType::Set(quoted(labels)?))
    } else {
        None
    }
}

/// The texts of a comma-separated list of quoted ones. The server doubles a
/// quote and escapes a backslash, NUL and line breaks, whatever the session's
/// `sql_mode`.
fn quoted(list: &str) -> Option<Vec<String>> {
    let mut labels = Vec::new();
    let mut characters = list.chars().peekable();

    loop {
        let mut label = String::new();

        while characters.next_if(|c| c.is_ascii_whitespace()).is_some() {}

        if characters.next()? != '\'' {
            return None;
        }

        loop {
            match characters.next()? {
                '\'' if characters.next_if_eq(&'\'').is_some() => label.push('\''),
                '\'' => break,
                '\\' => label.push(match characters.next()? {
                    '0' => '\0',
                    'n' => '\n',
                    'r' => '\r',
                    escaped => escaped,
                }),
                character => label.push(character),
            }
        }

        labels.push(label);

        while characters.next_if(|c| c.is_ascii_whitespace()).is_some() {}

        match characters.next() {
            None => return Some(labels),
            Some(',') => {}
            Some(_) => return None,
        }
    }
}
