//! The keywords of a query, and what they tell of the words after them.

use sqlparser::tokenizer::Token;

use super::links::{Frame, Holds, Part, Reading};
use super::relations::Pending;
use crate::fold::sql::cursor::Cursor;
use crate::fold::sql::objects::{Output, Reference, Seen};

/// Keywords that end the list of relations a query reads.
const AFTER_FROM: [&str; 12] = [
    "WHERE",
    "GROUP",
    "HAVING",
    "ORDER",
    "LIMIT",
    "OFFSET",
    "FETCH",
    "FOR",
    "UNION",
    "EXCEPT",
    "INTERSECT",
    "WINDOW",
];

/// Keywords that make one query of two.
const UNITE: [&str; 3] = ["UNION", "EXCEPT", "INTERSECT"];

/// The words of `JSON_TABLE` and `XMLTABLE` that say how a column is made.
const MAKING: [&str; 20] = [
    "NESTED",
    "PATH",
    "COLUMNS",
    "EXISTS",
    "FORMAT",
    "JSON",
    "ENCODING",
    "WITH",
    "WITHOUT",
    "CONDITIONAL",
    "UNCONDITIONAL",
    "ARRAY",
    "WRAPPER",
    "KEEP",
    "OMIT",
    "QUOTES",
    "SCALAR",
    "STRING",
    "EMPTY",
    "ERROR",
];

impl Reading<'_> {
    /// Passes the keyword that comes next, if it is one that tells what the
    /// words after it are.
    pub(super) fn keyword(&mut self) -> bool {
        if self.starts() || self.with() {
            return true;
        }

        if let Some(next) = self.clause() {
            if let Some(own) = self.frame() {
                *own = next;
            }

            self.cursor.at += 1;

            if self.cursor.follows(&["USING"]) {
                self.join_columns();
            }

            return true;
        }

        if self.cursor.eat(&["AS"]) {
            if self.top().cast {
                self.cast();
            } else if matches!(self.cursor.peek(), Some(Token::Word(_))) {
                self.cursor.at += 1;
            } else if matches!(self.top().holds, Holds::Function(_)) {
                self.column_list();
            }

            return true;
        }

        self.cursor.eat_any(&["ONLY", "LATERAL"])
    }

    /// Passes a keyword that starts a query, if one comes next.
    fn starts(&mut self) -> bool {
        let list = self.cursor.select_list();
        let table = self.cursor.is(&["TABLE"]);
        let rows = self.cursor.row_of_values();
        let part = match (&list, table, rows) {
            (Some(_), ..) => Part::Other,
            (None, true, _) => Part::From,
            (None, false, Some(_)) => Part::Rows,
            (None, false, None) => return false,
        };
        let outputs = if let Some(list) = list {
            self.labels.extend(list.labels);

            list.outputs
        } else if table {
            Some(vec![Output::All(None)])
        } else {
            rows.map(|count| {
                (1..=count)
                    .map(|number| Output::Named(format!("column{number}")))
                    .collect()
            })
        };
        let every: Vec<_> = outputs
            .iter()
            .flatten()
            .filter_map(|own| match own {
                Output::All(of) => Some(of.clone()),
                _ => None,
            })
            .collect();
        let at = self.begin(outputs);

        self.joined.truncate(self.top().joined_before);

        if let Some(own) = self.frame() {
            *own = Frame {
                query: true,
                part,
                relation: table,
                pending: Pending::On,
                row: false,
                seen: Seen::ALL,
                at,
                ..*own
            };
        }

        for of in every {
            self.refer(Reference::all(of));
        }

        self.cursor.at += 1;

        true
    }

    /// The frame after a keyword within a query, if it starts another part.
    fn clause(&mut self) -> Option<Frame> {
        let top = self.top();
        let cursor = self.cursor;
        let joins = top.part == Part::From;

        if cursor.is(&["FROM"]) {
            if !top.query || cursor.compares() {
                return Some(top);
            }

            self.joined.truncate(top.joined_before);

            return Some(Frame {
                part: Part::From,
                relation: true,
                pending: Pending::On,
                ..top
            });
        }

        if cursor.is(&["COLUMNS"]) && matches!(top.holds, Holds::Function(_)) {
            return Some(Frame {
                part: Part::Made,
                ..top
            });
        }

        if joins && cursor.is_any(&["JOIN", "ON", "USING", "NATURAL", "CROSS"]) {
            let conditions = cursor.is_any(&["ON", "USING"]);

            return Some(Frame {
                relation: cursor.is(&["JOIN"]),
                pending: if cursor.is(&["NATURAL"]) {
                    Pending::Natural
                } else if cursor.is(&["CROSS"]) {
                    Pending::Cross
                } else {
                    top.pending
                },
                seen: if conditions {
                    self.join_last()
                } else {
                    top.seen
                },
                ..top
            });
        }

        if !cursor.ends_part() {
            return None;
        }

        self.links.grouped |= cursor.is(&["GROUP"]);

        let united = top.united || cursor.is_any(&UNITE);

        if !top.query {
            return Some(Frame {
                part: Part::Other,
                united,
                ..top
            });
        }

        Some(Frame {
            part: if cursor.is(&["ORDER"]) {
                Part::Ordered
            } else if cursor.is(&["GROUP"]) {
                Part::Grouped
            } else if cursor.is(&["FOR"]) {
                Part::Locked
            } else {
                Part::Other
            },
            relation: false,
            seen: Seen::ALL,
            united,
            ..top
        })
    }

    /// Passes a word of the columns that `JSON_TABLE` or `XMLTABLE` makes,
    /// unless it is in an expression of a default.
    pub(super) fn made_column(&mut self) -> bool {
        let starts = self.cursor.follows(&["COLUMNS"])
            || matches!(self.cursor.back(1), Some(Token::Comma | Token::LParen));

        if self.cursor.is_any(&MAKING) && !(starts && self.cursor.is_made_column()) {
            self.cursor.at += 1;

            return true;
        }

        if !starts {
            return self.cursor.eat_any(&["ON", "FOR", "AS"]);
        }

        self.cursor.at += 1;

        if !self.cursor.eat(&["FOR", "ORDINALITY"]) {
            self.cast();
        }

        true
    }
}

impl<'a> Cursor<'a> {
    /// Whether a keyword comes next that ends the part of a query before it.
    pub(super) fn ends_part(&self) -> bool {
        self.is_any(&AFTER_FROM)
            && (!self.is_any(&["GROUP", "ORDER"]) || self.word_ahead(1).is_some_and(is_by))
            && !(self.is(&["FOR"]) && self.follows(&["COLLATION"]))
    }

    /// Whether the `FROM` here is that of `IS DISTINCT FROM`.
    pub(super) fn compares(&self) -> bool {
        self.follows(&["DISTINCT"]) && self.before().follows(&["IS", "NOT"])
    }

    /// Whether what is here is united with the query before it.
    pub(super) fn is_united(&self) -> bool {
        let apart = self.follows(&["ALL", "DISTINCT"]);

        self.follows(&UNITE) || apart && self.before().follows(&UNITE)
    }

    /// Whether the word here names a column to make, though it is one that says
    /// how: a type follows it, not a string or another of those words.
    fn is_made_column(&self) -> bool {
        let mut next = *self;

        next.at += 1;

        !self.is(&["COLUMNS"])
            && !next.string_ahead()
            && next.peek() != Some(&Token::LParen)
            && !(self.is(&["NESTED"]) && next.is(&["PATH"]))
    }

    /// How many columns the rows have that `VALUES` lists, if it comes next.
    fn row_of_values(&self) -> Option<usize> {
        let mut row = *self;

        if !row.eat(&["VALUES"]) {
            return None;
        }

        row.entries().map(|items| items.len())
    }
}

fn is_by(word: &str) -> bool {
    word.eq_ignore_ascii_case("BY")
}
