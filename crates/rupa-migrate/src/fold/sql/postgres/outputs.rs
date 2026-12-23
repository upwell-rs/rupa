//! The columns a query gives, by the names PostgreSQL has for those without
//! one of their own.

use sqlparser::tokenizer::Token;

use super::index_labels::Label;
use crate::fold::keywords;
use crate::fold::names::Qualified;
use crate::fold::sql::cursor::{Cursor, qualified};
use crate::fold::sql::objects::Output;

/// What PostgreSQL calls a value it has no name for.
const UNNAMED: &str = "?column?";

/// Words that don't name a value without `AS`, although one can end before
/// them.
const NO_LABELS: &str = "array as char character create day end except fetch filter for from grant \
     group having hour intersect into isnull limit minute month notnull offset on order over \
     overlaps precision returning second to union varying where window with within without year";

/// What the values of JSON are that `IS JSON` tests for.
const JSON_KINDS: [&str; 3] = ["OBJECT", "SCALAR", "VALUE"];

/// What follows `SELECT` up to its `FROM`.
pub(super) struct SelectList {
    /// `None` if it can't be read.
    pub(super) outputs: Option<Vec<Output>>,
    /// The tokens that name a column.
    pub(super) labels: Vec<usize>,
}

impl Cursor<'_> {
    /// The columns that the query which starts here gives, if it starts with
    /// `SELECT`.
    pub(super) fn select_list(mut self) -> Option<SelectList> {
        if !self.eat(&["SELECT"]) {
            return None;
        }

        if !self.eat(&["ALL"]) && self.eat(&["DISTINCT"]) && self.eat(&["ON"]) {
            self.skip_parens().ok()?;
        }

        let start = self.at;

        while !self.ends_list(start) {
            if self.skip_item().is_err() {
                break;
            }
        }

        let items = self.slice(start, self.at).items();
        let items: Option<Vec<_>> = items
            .ok()
            .map(|own| own.into_iter().map(Self::labelled).collect());

        Some(SelectList {
            labels: items
                .iter()
                .flatten()
                .filter_map(|(_, label)| label.map(|own| own.at))
                .collect(),
            outputs: items.map(|own| {
                own.into_iter()
                    .map(|(value, label)| match label {
                        Some(mut label) => label.ident().map_or(Output::Unsure, Output::Named),
                        None => value.output(),
                    })
                    .collect()
            }),
        })
    }

    /// The name of the first column the query here gives, if it is known.
    pub(super) fn first_output(self) -> Option<String> {
        match self.select_list()?.outputs?.into_iter().next()? {
            Output::Named(name) => Some(name),
            Output::All(_) | Output::Unsure => None,
        }
    }

    /// Whether the list of columns from `start` on ends here.
    fn ends_list(&self, start: usize) -> bool {
        let named =
            self.at > start && self.follows(&["AS"]) || self.back(1) == Some(&Token::Period);
        let from = self.is(&["FROM"]) && (self.at == start || !self.compares());

        matches!(self.peek(), None | Some(Token::RParen | Token::SemiColon))
            || !named && (from || self.ends_part() || self.is(&["INTO"]))
    }

    /// The value and its name, if it has one, of the item of a list that is up
    /// to the end.
    fn labelled(self) -> (Self, Option<Self>) {
        let last = self.slice(self.end.saturating_sub(1), self.end);
        let word = matches!(last.peek(), Some(Token::Word(_))) && last.at > self.at;

        if word && last.follows(&["AS"]) {
            (self.slice(self.at, last.at - 1), Some(last))
        } else if word && last.is_label() {
            (self.slice(self.at, last.at), Some(last))
        } else {
            (self, None)
        }
    }

    /// Whether the last word of an item, which is here, names the value before
    /// it.
    fn is_label(&self) -> bool {
        let syntax = self
            .word_ahead(0)
            .is_some_and(|word| keywords::has(NO_LABELS, word));
        let zone = self.is(&["ZONE"]) && self.follows(&["TIME"]);
        let local = self.is(&["LOCAL"]) && self.follows(&["AT"]) && self.before().follows_value();
        let json = self.is_any(&JSON_KINDS)
            && self.follows(&["JSON"])
            && self.before().follows(&["IS", "NOT"]);

        self.follows_value() && !syntax && !zone && !local && !json
    }

    /// What the value up to the end, which has no name of its own, is.
    fn output(mut self) -> Output {
        if let Some(of) = self.every() {
            return Output::All(of);
        }

        let label = self.figured().map(Label::into_name);
        let inner = self.parens().ok().filter(|own| !own.holds_query());

        match inner.filter(|_| self.is_done()) {
            Some(inner) if inner.items().is_ok_and(|items| items.len() == 1) => inner.output(),
            _ => label.map_or(Output::Unsure, |own| {
                Output::Named(own.unwrap_or_else(|| UNNAMED.to_owned()))
            }),
        }
    }

    /// Whether `*`, `t.*` or `(t).*` is all there is up to the end, and of
    /// what.
    fn every(mut self) -> Option<Option<Qualified>> {
        let last = self.slice(self.end.saturating_sub(1), self.end);

        if last.peek() != Some(&Token::Mul) || last.at < self.at {
            return None;
        }

        if last.at == self.at {
            return Some(None);
        }

        let dot = last.before();

        if self.skip_parens().is_ok()
            && self.at > 0
            && self.at == dot.at
            && let Some(row) = dot.row()
        {
            return Some(Some(row));
        }

        let mut parts = self.slice(self.at, dot.at).dotted().ok()?;
        let name = parts.pop()?;

        Some(Some(qualified(parts.pop(), name)))
    }
}
