//! What the next word of a query can be.

use sqlparser::tokenizer::Token;

use super::queries::is_syntax;
use crate::fold::expression::is_any;
use crate::fold::keywords;
use crate::fold::names::Qualified;
use crate::fold::sql::cursor::Cursor;

/// Keywords that can be a column's name, and after which one can come.
pub(super) const OPERATORS: [&str; 7] = [
    "BETWEEN", "BY", "ESCAPE", "SET", "VALUES", "PASSING", "OVER",
];

/// Reserved words that are a value, or end one.
const VALUES: [&str; 18] = [
    "END",
    "NULL",
    "TRUE",
    "FALSE",
    "ISNULL",
    "NOTNULL",
    "USER",
    "CURRENT_USER",
    "SESSION_USER",
    "SYSTEM_USER",
    "CURRENT_ROLE",
    "CURRENT_CATALOG",
    "CURRENT_SCHEMA",
    "CURRENT_DATE",
    "CURRENT_TIME",
    "CURRENT_TIMESTAMP",
    "LOCALTIME",
    "LOCALTIMESTAMP",
];

/// The first word in the parentheses of some functions, which says what the
/// next is.
const FIRST_WORDS: [(&str, &[&str]); 4] = [
    ("XMLELEMENT", &["NAME"]),
    ("XMLPI", &["NAME"]),
    ("XMLPARSE", &["DOCUMENT", "CONTENT"]),
    ("XMLSERIALIZE", &["DOCUMENT", "CONTENT"]),
];

impl Cursor<'_> {
    /// Whether a word comes next that can be a name.
    pub(super) fn is_named_word(&self) -> bool {
        match self.peek() {
            Some(Token::Word(word)) => {
                word.quote_style.is_some() || keywords::can_be_column(&word.value)
            }
            _ => false,
        }
    }

    /// Whether a word comes next that is a value of its own.
    pub(super) fn is_known_value(&self) -> bool {
        self.is_any(&VALUES)
    }

    /// Whether a string comes next.
    pub(super) fn string_ahead(mut self) -> bool {
        self.string().is_ok()
    }

    /// The cursor one token before this one.
    pub(super) const fn before(&self) -> Self {
        Self {
            at: self.at.saturating_sub(1),
            ..*self
        }
    }

    /// Whether the token before this one is one of the keywords `words`.
    pub(super) fn follows(&self, words: &[&str]) -> bool {
        self.at > 0 && self.before().is_any(words)
    }

    /// Whether `name`, which starts here, can be a column: it is no keyword,
    /// and doesn't come after a value.
    pub(super) fn is_value(&self, name: &Qualified) -> bool {
        (name.schema.is_some() || self.is_named_word()) && !self.follows_value()
    }

    /// Whether a value, or its type, ends right before here, so that a word
    /// here is syntax or a name for it.
    pub(super) fn follows_value(&self) -> bool {
        let before = self.before();

        match self.back(1) {
            Some(Token::Word(word)) if word.quote_style.is_some() => true,
            Some(Token::Word(_)) if before.back(1) == Some(&Token::Period) => true,
            Some(Token::Word(word)) => {
                let operates = is_any(&word.value, &OPERATORS)
                    || before.is_any(&["VALUE"]) && before.follows_value()
                    || before.is_at_zone()
                    || before.is_first_word() && !before.is(&["NAME"]);

                before.is_known_value() || keywords::can_be_column(&word.value) && !operates
            }
            Some(Token::RParen) => self.is_alias(),
            Some(Token::Number(..) | Token::RBracket | Token::Placeholder(_)) => true,
            Some(_) => before.string_ahead(),
            None => false,
        }
    }

    /// Whether the word here only says what the next is, as the first in the
    /// parentheses of some functions.
    pub(super) fn is_first_word(&self) -> bool {
        self.function().is_some_and(|function| {
            FIRST_WORDS
                .iter()
                .any(|(own, words)| is_any(function, &[own]) && self.is_any(words))
        }) && !matches!(self.ahead(1), Some(Token::Comma | Token::RParen))
    }

    /// Whether the word here is the last of `AT TIME ZONE`.
    fn is_at_zone(&self) -> bool {
        self.is(&["ZONE"]) && self.follows(&["TIME"]) && self.before().follows(&["AT"])
    }

    /// Whether the parentheses that open here are those of a call, or of a
    /// keyword that takes a list or a query as one.
    pub(super) fn is_called(&self) -> bool {
        match self.back(1) {
            Some(Token::Word(word)) => {
                word.quote_style.is_some() || !is_syntax(&word.value) && !self.is_united()
            }
            _ => false,
        }
    }

    /// Whether the word before the parentheses that open here takes a query, so
    /// that they aren't those of a call if they hold one.
    pub(super) fn takes_query(&self) -> bool {
        self.follows(&["IN", "ANY", "SOME", "ALL", "EXISTS", "ARRAY", "RETURN"])
    }

    /// Whether the parentheses that open here make a row of what they hold.
    pub(super) fn is_row(&self) -> bool {
        self.follows(&["ROW"])
            || !self.is_called() && self.entries().is_some_and(|items| items.len() > 1)
    }

    /// Whether the parentheses that open here are those of `DISTINCT ON`.
    pub(super) fn is_distinct_on(&self) -> bool {
        self.follows(&["ON"]) && self.before().follows(&["DISTINCT"])
    }
}
