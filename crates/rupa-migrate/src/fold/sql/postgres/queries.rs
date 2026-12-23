//! Queries and changes of rows, and whether what they call may change the
//! schema.

use sqlparser::tokenizer::Token;

use super::built_in::built_in;
use crate::fold::sql::change::{Called, Change};
use crate::fold::sql::cursor::{Cursor, Read, Unread};
use crate::fold::sql::lifetime::TEMPORARY;
use crate::fold::sql::named::NewObject;

/// The schema of PostgreSQL's own functions.
pub(in crate::fold::sql) const CATALOG: &str = "pg_catalog";

/// The keywords parentheses follow without a call.
const KEYWORDS: [&str; 35] = [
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
    "GROUP",
    "TO",
];

/// PostgreSQL's own functions that can be called without arguments and aren't
/// listed as ones that change no schema, but for those that start with
/// [`OWN`].
const BARE: [&str; 9] = [
    "binary_upgrade_create_conflict_detection_slot",
    "current_query",
    "getdatabaseencoding",
    "getpgusername",
    "icu_unicode_version",
    "plpgsql_call_handler",
    "txid_current_if_assigned",
    "txid_current_snapshot",
    "unicode_version",
];

/// How many of PostgreSQL's own functions start.
pub(in crate::fold::sql) const OWN: &str = "pg_";

/// How a change of rows starts.
const DATA: [&str; 4] = ["INSERT", "UPDATE", "DELETE", "MERGE"];

/// Whether `name`, which parentheses follow, is a keyword or a function that
/// changes no schema.
pub(in crate::fold::sql) fn is_known_call(name: &str) -> bool {
    built_in(name).is_some() || is_syntax(name)
}

/// Whether `name()` may call a function of PostgreSQL.
pub(in crate::fold::sql) fn is_bare_call(name: &str) -> bool {
    is_known_call(name) || BARE.contains(&name) || name.starts_with(OWN)
}

/// Whether `name` is a keyword that parentheses follow without a call.
pub(in crate::fold::sql) fn is_syntax(name: &str) -> bool {
    KEYWORDS.iter().any(|own| own.eq_ignore_ascii_case(name))
}

impl<'a> Cursor<'a> {
    /// A query or a change of rows from its first keyword on. It changes no
    /// schema unless it makes a table or calls a function that may.
    pub(super) fn query(mut self) -> Read<Change> {
        let called = self.called()?;

        while !self.is_done() && !self.is(&["SELECT"]) {
            if self.is_any(&DATA) {
                self.target().ok_or(Unread)?;

                return Ok(Change::Data(called));
            }

            self.skip_item()?;
        }

        while !self.is_done() {
            if self.eat(&["INTO"]) {
                return self.select_into(called);
            }

            self.skip_item()?;
        }

        Ok(Change::Query(called))
    }

    /// Whether a query or a change of rows comes next.
    pub(super) fn starts_query(&self) -> bool {
        self.is_any(&["SELECT", "WITH", "VALUES", "TABLE"]) || self.is_any(&DATA)
    }

    /// Whether what is here is a query, or starts with one in parentheses of its
    /// own that aren't those of a joined relation.
    pub(super) fn holds_query(mut self) -> bool {
        let mut open = 0_usize;

        while self.eat_token(&Token::LParen) {
            open += 1;
        }

        if !self.starts_query() {
            return false;
        }

        let mut depth = open;

        while open > 0 {
            match self.next() {
                Ok(Token::LParen) => depth += 1,
                Ok(Token::RParen) => depth -= 1,
                Ok(_) => {}
                Err(_) => return false,
            }

            if depth < open {
                open = depth;

                if !matches!(self.peek(), None | Some(Token::RParen)) && !self.ends_part() {
                    return false;
                }
            }
        }

        true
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
            return Ok(Called::nothing());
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

        Ok(Called::nothing())
    }

    /// What the query or change of rows up to the end calls. One that changes
    /// PostgreSQL's own catalog changes the schema itself, and isn't read.
    fn called(self) -> Read<Called> {
        let mut names = Vec::new();
        let mut unknown = false;

        for at in self.at..self.end {
            let here = Self { at, ..self };
            let starts =
                at == self.at || matches!(here.back(1), Some(Token::LParen | Token::RParen));

            if starts && here.target() == Some(Target::Catalog) {
                return Err(Unread);
            }

            if here.ahead(1) == Some(&Token::LParen) && here.is_call() {
                match here.listed() {
                    Some(name) if names.contains(&name) => {}
                    Some(name) => names.push(name),
                    None => unknown = true,
                }
            }
        }

        Ok(if unknown {
            Called::Unknown
        } else {
            Called::BuiltIn(names)
        })
    }

    /// The token `count` tokens before this one.
    pub(super) fn back(&self, count: usize) -> Option<&'a Token> {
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

    /// The name here from its schema on, if it is written with one.
    fn named(&self) -> Self {
        let mut first = *self;

        while first.back(1) == Some(&Token::Period) && first.at > 1 {
            first.at -= 2;
        }

        first
    }

    /// Whether the token here, which parentheses follow, is the name of a
    /// function, and not a keyword, a type, or a relation with its columns.
    fn is_call(&self) -> bool {
        let first = self.named();
        let in_with = first.follows(&["WITH", "RECURSIVE"]) || first.back(1) == Some(&Token::Comma);

        matches!(self.peek(), Some(Token::Word(_)))
            && first.back(1) != Some(&Token::DoubleColon)
            && !first.follows(&["AS", "INTO", "ORDINALITY"])
            && !(in_with && self.is_common_table())
            && !(first.at == self.at && self.is_any(&KEYWORDS))
            && !first.is_alias()
    }

    /// Whether what is here is the alias of the function or query whose
    /// parentheses end before it. After those of `DISTINCT ON` and `OPERATOR`
    /// comes a value.
    pub(super) fn is_alias(&self) -> bool {
        let mut depth = 0_usize;

        if self.back(1) != Some(&Token::RParen) {
            return false;
        }

        let open = (0..self.at).rev().find(|&at| {
            match self.statement.tokens[at].token {
                Token::RParen => depth += 1,
                Token::LParen => depth -= 1,
                _ => {}
            }

            depth == 0
        });

        !open
            .map(|at| Self { at, ..*self })
            .is_some_and(|open| open.is_distinct_on() || open.follows(&["OPERATOR"]))
    }

    /// The function of PostgreSQL's own that the name here is, if it is one
    /// that changes no schema.
    fn listed(&self) -> Option<&'static str> {
        let mut first = self.named();
        let own = first.at == self.at
            || first
                .dotted()
                .is_ok_and(|parts| matches!(parts.as_slice(), [schema, _] if schema == CATALOG));

        built_in(self.word_ahead(0).filter(|_| own)?)
    }

    /// Whether `name (columns) AS (query)` comes next.
    pub(super) fn is_common_table(mut self) -> bool {
        self.at += 1;

        let passed = self.skip_parens().is_ok() && self.eat(&["AS"]);

        self.eat(&["NOT"]);
        self.eat(&["MATERIALIZED"]);

        passed && self.parens().is_ok_and(Self::holds_query)
    }

    /// What follows `INTO`, which makes a table.
    fn select_into(mut self, called: Called) -> Read<Change> {
        if !self.eat_any(&["TEMP", "TEMPORARY"]) {
            return Err(Unread);
        }

        self.eat(&["TABLE"]);

        Ok(NewObject {
            called,
            ..NewObject::temporary(self.name()?)
        }
        .into())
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
