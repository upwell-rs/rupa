//! Queries and changes of rows, and whether what they call may change the
//! schema.

use sqlparser::tokenizer::Token;

use super::programs::Lifetime;
use crate::fold::sql::asides::TEMPORARY;
use crate::fold::sql::change::{Called, Change};
use crate::fold::sql::cursor::{Cursor, Read, Unread};

/// The schema of PostgreSQL's own functions.
const CATALOG: &str = "pg_catalog";

/// The functions a migration's queries call that change no schema.
const HARMLESS: [&str; 38] = [
    "setval",
    "nextval",
    "currval",
    "lastval",
    "pg_get_serial_sequence",
    "coalesce",
    "nullif",
    "greatest",
    "least",
    "max",
    "min",
    "count",
    "sum",
    "avg",
    "now",
    "lower",
    "upper",
    "length",
    "concat",
    "format",
    "cast",
    "extract",
    "row",
    "exists",
    "in",
    "any",
    "all",
    "some",
    "array",
    "over",
    "filter",
    "values",
    "to_char",
    "to_regclass",
    "date_trunc",
    "generate_series",
    "gen_random_uuid",
    "current_setting",
];

/// The keywords parentheses follow without a call.
const KEYWORDS: [&str; 33] = [
    "AS",
    "FROM",
    "WHERE",
    "AND",
    "OR",
    "NOT",
    "ON",
    "JOIN",
    "SELECT",
    "BY",
    "THEN",
    "ELSE",
    "WHEN",
    "UNION",
    "EXCEPT",
    "INTERSECT",
    "LATERAL",
    "MATERIALIZED",
    "DISTINCT",
    "HAVING",
    "CONFLICT",
    "USING",
    "SET",
    "INSERT",
    "CASE",
    "LIKE",
    "ILIKE",
    "BETWEEN",
    "LIMIT",
    "OFFSET",
    "RETURNING",
    "ONLY",
    "INTO",
];

/// How a change of rows starts.
const DATA: [&str; 4] = ["INSERT", "UPDATE", "DELETE", "MERGE"];

/// Whether `name`, which parentheses follow, is a keyword or a function that
/// changes no schema.
pub(in crate::fold::sql) fn is_known_call(name: &str) -> bool {
    HARMLESS
        .iter()
        .chain(&KEYWORDS)
        .any(|own| own.eq_ignore_ascii_case(name))
}

impl Cursor<'_> {
    /// A query or a change of rows from its first keyword on. It changes no
    /// schema unless it makes a table or calls a function that may.
    pub(super) fn query(mut self) -> Read<Change> {
        let called = self.called()?;

        while !self.is_done() && !self.is(&["SELECT"]) {
            if self.is_any(&DATA) {
                self.target().ok_or(Unread)?;

                return Ok(match called {
                    Called::Harmless => Change::Nothing,
                    Called::Unknown => Change::Calls,
                });
            }

            self.skip_item()?;
        }

        while !self.is_done() {
            if self.eat(&["INTO"]) {
                return self.select_into(called);
            }

            self.skip_item()?;
        }

        match called {
            Called::Harmless => Ok(Change::Nothing),
            Called::Unknown => Err(Unread),
        }
    }

    /// Whether a query or a change of rows comes next.
    pub(super) fn starts_query(&self) -> bool {
        self.is_any(&["SELECT", "WITH", "VALUES", "TABLE"]) || self.is_any(&DATA)
    }

    /// What follows `EXPLAIN`, which with `ANALYZE` runs the statement.
    pub(super) fn explain(mut self) -> Read<Change> {
        let mut runs = self.eat_any(&["ANALYZE", "ANALYSE"]);

        self.eat(&["VERBOSE"]);

        if !runs && self.peek() == Some(&Token::LParen) {
            for mut option in self.parens()?.items()? {
                if option.eat_any(&["ANALYZE", "ANALYSE"]) {
                    let value = option.rest().trim_matches('\'');

                    runs = !["false", "off", "0"]
                        .iter()
                        .any(|off| value.eq_ignore_ascii_case(off));
                }
            }
        }

        if runs {
            self.statement()
        } else {
            Ok(Change::Nothing)
        }
    }

    /// What the query after an `AS` calls, which fills what the statement
    /// makes. A prepared statement may call anything, and nothing runs
    /// `WITH NO DATA`.
    pub(super) fn called_after_as(mut self) -> Read<Called> {
        if self.ends(&["WITH", "NO", "DATA"]) {
            return Ok(Called::Harmless);
        }

        while !self.is_done() {
            if self.eat(&["AS"]) {
                return if self.is(&["EXECUTE"]) {
                    Ok(Called::Unknown)
                } else {
                    self.called()
                };
            }

            self.skip_item()?;
        }

        Ok(Called::Harmless)
    }

    /// What the query or change of rows up to the end calls. One that changes
    /// PostgreSQL's own catalog changes the schema itself, and isn't read.
    fn called(self) -> Read<Called> {
        let mut called = Called::Harmless;

        for at in self.at..self.end {
            let here = Self { at, ..self };
            let starts =
                at == self.at || matches!(here.back(1), Some(Token::LParen | Token::RParen));

            if starts && here.target() == Some(Target::Catalog) {
                return Err(Unread);
            }

            if here.ahead(1) == Some(&Token::LParen) && !here.is_harmless() {
                called = Called::Unknown;
            }
        }

        Ok(called)
    }

    /// The token `count` tokens before this one.
    fn back(&self, count: usize) -> Option<&Token> {
        let at = self.at.checked_sub(count)?;

        Some(&self.statement.tokens[at].token)
    }

    /// The table whose rows the statement here changes, if it changes any.
    fn target(mut self) -> Option<Target> {
        if !self.eat(&["UPDATE"])
            && !self.eat(&["INSERT", "INTO"])
            && !self.eat(&["DELETE", "FROM"])
            && !self.eat(&["MERGE", "INTO"])
        {
            return None;
        }

        self.eat(&["ONLY"]);

        let target = self.name().ok()?;
        let catalog = target.name.starts_with("pg_")
            || target
                .schema
                .is_some_and(|schema| schema.starts_with("pg_") && schema != TEMPORARY);

        Some(if catalog {
            Target::Catalog
        } else {
            Target::Table
        })
    }

    /// Whether the token here, which parentheses follow, isn't the name of a
    /// function that may change a schema.
    fn is_harmless(&self) -> bool {
        if !matches!(self.peek(), Some(Token::Word(_))) {
            return true;
        }

        let mut first = *self;

        while first.back(1) == Some(&Token::Period) && first.at > 1 {
            first.at -= 2;
        }

        let before = first.at.checked_sub(1).map(|at| Self { at, ..*self });
        let follows = |words: &[&str]| before.is_some_and(|own| own.is_any(words));

        if first.back(1) == Some(&Token::DoubleColon)
            || follows(&["AS", "INTO"])
            || (follows(&["WITH", "RECURSIVE"]) || first.back(1) == Some(&Token::Comma))
                && self.is_common_table()
        {
            return true;
        }

        if first.at == self.at {
            return self.is_any(&HARMLESS) || self.is_any(&KEYWORDS);
        }

        first
            .dotted()
            .is_ok_and(|parts| matches!(parts.as_slice(), [schema, _] if schema == CATALOG))
            && self.is_any(&HARMLESS)
    }

    /// Whether `name (columns) AS (query)` comes next.
    fn is_common_table(mut self) -> bool {
        self.at += 1;

        let passed = self.skip_parens().is_ok() && self.eat(&["AS"]);

        self.eat(&["NOT"]);
        self.eat(&["MATERIALIZED"]);

        passed && self.parens().is_ok_and(|query| query.starts_query())
    }

    /// What follows `INTO`, which makes a table.
    fn select_into(mut self, called: Called) -> Read<Change> {
        if !self.eat_any(&["TEMP", "TEMPORARY"]) {
            return Err(Unread);
        }

        self.eat(&["TABLE"]);

        Ok(Change::CreateAside {
            name: self.created(Lifetime::Temporary)?,
            called,
        })
    }
}

/// The table whose rows a statement changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    /// One of the user's.
    Table,
    /// One of PostgreSQL's own.
    Catalog,
}
