//! Names and text quoted for the statements rupa writes itself.

use rupa_core::DialectId;

/// `name` as a quoted identifier: in backticks on MySQL, in double quotes on
/// the other engines.
pub(crate) fn identifier(name: &str, dialect: DialectId) -> String {
    match dialect {
        DialectId::MySql => format!("`{}`", name.replace('`', "``")),
        _ => format!("\"{}\"", name.replace('"', "\"\"")),
    }
}

/// `text` as a string literal. On MySQL a backslash escapes, so it is
/// doubled like a quote.
pub(crate) fn literal(text: &str, dialect: DialectId) -> String {
    let quoted = text.replace('\'', "''");

    match dialect {
        DialectId::MySql => format!("'{}'", quoted.replace('\\', r"\\")),
        _ => format!("'{quoted}'"),
    }
}
