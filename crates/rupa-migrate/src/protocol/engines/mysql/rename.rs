//! `RENAME COLUMN` of a column that CHECK constraints use. MySQL refuses it
//! (`ERROR 3959`), and `[u8; N]` columns carry rupa's own length check, so
//! the engine rewrites those checks around the rename. Any other check on
//! the column is refused, never rewritten by guessing.

use std::borrow::Cow;

use rupa_core::Value;
use rupa_core::ir::TableRef;

use crate::ValidationError;

/// The CHECK constraints of table `?` in schema `?` (`NULL`: the selected
/// database), as name and normalized clause, in name order.
pub const CHECKS: &str = "
    SELECT tc.CONSTRAINT_NAME, cc.CHECK_CLAUSE
    FROM information_schema.TABLE_CONSTRAINTS AS tc
    JOIN information_schema.CHECK_CONSTRAINTS AS cc
      ON cc.CONSTRAINT_SCHEMA = tc.CONSTRAINT_SCHEMA AND cc.CONSTRAINT_NAME = tc.CONSTRAINT_NAME
    WHERE tc.CONSTRAINT_TYPE = 'CHECK'
      AND tc.TABLE_SCHEMA = COALESCE(?, DATABASE()) AND tc.TABLE_NAME = ?
    ORDER BY tc.CONSTRAINT_NAME";

/// The parameters of [`CHECKS`] for `table`.
pub fn checks_params(table: TableRef) -> [Value; 2] {
    let schema = table
        .schema
        .map_or(Value::Null(rupa_core::SqlType::Text), |schema| {
            Value::Text(schema.to_owned())
        });

    [schema, Value::Text(table.name.to_owned())]
}

/// rupa's length check, as MySQL normalizes it: `(length(`col`) = N)` or
/// `(length(`col`) <= N)`.
#[derive(Debug, PartialEq, Eq)]
struct LengthCheck<'clause> {
    op: &'clause str,
    n: &'clause str,
}

/// The statement that renames `from` to `to` on `table`, given the table's
/// CHECK constraints as `checks` rows of name and clause. Without checks on
/// `from` it is `rendered`, the planned `ALTER TABLE .. RENAME COLUMN`.
/// Otherwise each check is dropped and re-created over `to` in the same
/// `ALTER TABLE`, which MySQL applies atomically, so a failure leaves the
/// table as it was. A check that is not rupa's length check is refused.
pub fn statement<'r>(
    rendered: &'r str,
    table: TableRef,
    from: &str,
    to: &str,
    checks: Vec<Vec<Value>>,
) -> Result<Cow<'r, str>, ValidationError> {
    let mut statement = Cow::Borrowed(rendered);

    for row in checks {
        let Ok([Value::Text(name), Value::Text(clause)]) = <[Value; 2]>::try_from(row) else {
            continue;
        };

        if !references(&clause, from) {
            continue;
        }

        let Some(check) = length_check(&clause, from) else {
            return Err(ValidationError::CheckedRename {
                table: table.name.to_owned(),
                column: from.to_owned(),
                constraint: name,
            });
        };
        let sql = statement.to_mut();

        sql.push_str(", DROP CHECK ");
        quote(&name, sql);
        sql.push_str(", ADD CONSTRAINT ");
        quote(&name, sql);
        sql.push_str(" CHECK (length(");
        quote(to, sql);
        sql.push_str(") ");
        sql.push_str(check.op);
        sql.push(' ');
        sql.push_str(check.n);
        sql.push(')');
    }

    Ok(statement)
}

/// Appends `ident` as a MySQL quoted identifier.
fn quote(ident: &str, out: &mut String) {
    out.push('`');

    for c in ident.chars() {
        if c == '`' {
            out.push('`');
        }

        out.push(c);
    }

    out.push('`');
}

/// The quoted identifier `input` starts with, unescaped, and the rest.
pub(super) fn quoted(input: &str) -> Option<(Cow<'_, str>, &str)> {
    let body = input.strip_prefix('`')?;
    let mut ident = Cow::Borrowed("");
    let mut start = 0;
    let mut chars = body.char_indices();

    while let Some((at, c)) = chars.next() {
        if c != '`' {
            continue;
        }

        if body[at + 1..].starts_with('`') {
            ident.to_mut().push_str(&body[start..=at]);
            chars.next();
            start = at + 2;

            continue;
        }

        let tail = &body[start..at];

        match &mut ident {
            Cow::Borrowed(_) => ident = Cow::Borrowed(tail),
            Cow::Owned(owned) => owned.push_str(tail),
        }

        return Some((ident, &body[at + 1..]));
    }

    None
}

/// Whether the normalized `clause` names column `column` (case-insensitive,
/// as MySQL column names are) outside its string literals.
fn references(clause: &str, column: &str) -> bool {
    let mut rest = clause;

    while let Some(at) = rest.find(['`', '\'', '"']) {
        rest = &rest[at..];

        if rest.starts_with('`') {
            let Some((ident, tail)) = quoted(rest) else {
                return false;
            };

            if ident.eq_ignore_ascii_case(column) {
                return true;
            }

            rest = tail;
        } else {
            rest = skip_literal(rest);
        }
    }

    false
}

/// `input` past the string literal it starts with: `\` escapes the next
/// character, and a doubled quote is one quote.
fn skip_literal(input: &str) -> &str {
    let mut chars = input.char_indices();
    let Some((_, quote)) = chars.next() else {
        return input;
    };

    while let Some((at, c)) = chars.next() {
        if c == '\\' {
            chars.next();
        } else if c == quote {
            if input[at + 1..].starts_with(quote) {
                chars.next();
            } else {
                return &input[at + 1..];
            }
        }
    }

    ""
}

/// `clause` as rupa's length check on `column`, if it is exactly one.
fn length_check<'clause>(clause: &'clause str, column: &str) -> Option<LengthCheck<'clause>> {
    let prefix = clause.get(..8)?;

    if !prefix.eq_ignore_ascii_case("(length(") {
        return None;
    }

    let (ident, rest) = quoted(&clause[8..])?;

    if !ident.eq_ignore_ascii_case(column) {
        return None;
    }

    let rest = rest.strip_prefix(") ")?;
    let (op, rest) = rest.split_once(' ')?;
    let n = rest.strip_suffix(')')?;

    if !matches!(op, "=" | "<=") || n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }

    Some(LengthCheck { op, n })
}

#[cfg(test)]
mod tests;
