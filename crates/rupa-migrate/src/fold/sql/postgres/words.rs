//! What the next word of a query can be.

use sqlparser::tokenizer::Token;

use crate::fold::expression::is_any;
use crate::fold::keywords;
use crate::fold::names::Qualified;
use crate::fold::sql::cursor::Cursor;

/// Keywords that can be a column's name, and after which one can come.
pub(super) const OPERATORS: [&str; 7] = [
    "BETWEEN", "BY", "ZONE", "ESCAPE", "SET", "VALUES", "PASSING",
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

    /// Whether a string comes next.
    pub(super) fn string_ahead(mut self) -> bool {
        self.string().is_ok()
    }

    /// Whether `name`, which starts here, can be a column: it is no keyword,
    /// and no name for the value before it.
    pub(super) fn is_value(&self, name: &Qualified) -> bool {
        let known = name.schema.is_some() || self.is_named_word();
        let named = match self.back(1) {
            Some(Token::Word(word)) => {
                word.quote_style.is_some()
                    || (keywords::can_be_column(&word.value) && !is_any(&word.value, &OPERATORS))
            }
            Some(
                Token::Number(..)
                | Token::RBracket
                | Token::SingleQuotedString(_)
                | Token::EscapedStringLiteral(_)
                | Token::DollarQuotedString(_),
            ) => true,
            _ => false,
        };

        known && !named
    }
}

/// Whether `word` starts with `start`, in any case.
pub(super) fn starts_with(word: &str, start: &str) -> bool {
    word.get(..start.len())
        .is_some_and(|own| own.eq_ignore_ascii_case(start))
}
