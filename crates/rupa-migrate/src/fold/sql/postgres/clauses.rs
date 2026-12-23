//! The keywords of a query, and what they tell of the words after them.

use sqlparser::tokenizer::Token;

use super::links::{Frame, Part, Reading};
use crate::fold::expression::is_any;
use crate::fold::sql::cursor::Cursor;
use crate::fold::sql::objects::Reference;

/// Keywords that end the list of relations a query reads.
pub(super) const AFTER_FROM: [&str; 12] = [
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

impl Reading<'_> {
    /// Passes the keyword that comes next, if it is one that tells what the
    /// words after it are.
    pub(super) fn keyword(&mut self) -> bool {
        let top = self.top();
        let next = self.query_frame().or_else(|| self.clause());

        if let Some(next) = next {
            if let Some(own) = self.frame() {
                *own = next;
            }

            self.cursor.at += 1;

            return true;
        }

        if self.cursor.is(&["AS"]) {
            self.cursor.at += 1;

            if top.cast {
                self.cast();
            } else if matches!(self.cursor.peek(), Some(Token::Word(_)))
                && !self.cursor.is_any(&["NOT", "MATERIALIZED"])
            {
                self.pass_alias();
            }

            return true;
        }

        let passed = self.cursor.is_any(&["ONLY", "LATERAL"]);

        self.cursor.at += usize::from(passed);

        passed
    }

    /// The frame after a keyword that starts a query.
    fn query_frame(&mut self) -> Option<Frame> {
        let top = self.top();
        let table = self.cursor.is(&["TABLE"]);

        if !table && !self.cursor.is(&["SELECT"]) {
            return None;
        }

        let at = self.begin(top.outer);
        let next = Frame {
            query: true,
            part: if table { Part::From } else { Part::Selected },
            relation: table,
            at,
            ..top
        };

        if table {
            self.links.every = true;
            self.links.queries[at].named.push(Reference::all(None));
        }

        Some(next)
    }

    /// The frame after a keyword within a query, if it starts another part.
    fn clause(&mut self) -> Option<Frame> {
        let top = self.top();
        let cursor = self.cursor;

        if cursor.is(&["FROM"]) {
            let compares = self.follows(&["DISTINCT"])
                && matches!(
                    cursor.back(2),
                    Some(Token::Word(word)) if is_any(&word.value, &["IS", "NOT"])
                );
            let lists = top.query && !compares;

            return Some(Frame {
                part: if lists { Part::From } else { top.part },
                relation: lists,
                ..top
            });
        }

        if cursor.is(&["JOIN"]) {
            return Some(Frame {
                relation: top.part == Part::From,
                ..top
            });
        }

        if cursor.is(&["NATURAL"]) && top.part == Part::From {
            self.query().natural = true;
            self.links.every = true;

            return Some(top);
        }

        if cursor.is(&["USING"]) && top.part == Part::From {
            self.join_columns();

            return Some(top);
        }

        if !cursor.is_any(&AFTER_FROM) {
            return None;
        }

        self.links.grouped |= cursor.is(&["GROUP"]);

        Some(Frame {
            part: if cursor.is(&["ORDER"]) {
                Part::Ordered
            } else {
                Part::Other
            },
            relation: false,
            united: top.united || cursor.is_any(&["UNION", "EXCEPT", "INTERSECT"]),
            ..top
        })
    }

    /// Reads the columns in the parentheses after `USING`, and stays before the
    /// last of those.
    fn join_columns(&mut self) {
        let mut ahead = self.cursor;

        ahead.at += 1;

        let columns = ahead.parens().and_then(Cursor::items);
        let Ok(columns) = columns else {
            return;
        };

        for mut item in columns {
            if let Ok(name) = item.ident() {
                self.query().joined.push(name.clone());
                self.refer(Reference::value(name));
            }
        }

        self.cursor.at = ahead.at - 1;
    }
}
