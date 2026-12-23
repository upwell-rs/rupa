//! What PostgreSQL calls an expression in the name of an unnamed index or among
//! the columns of a query, as its `FigureColnameInternal` works it out.

use sqlparser::tokenizer::Token;

use crate::fold::keywords::{INTERVAL_FIELDS, RESERVED, has};
use crate::fold::sql::change::DataType;
use crate::fold::sql::cursor::{Cursor, Read, Unread};

/// Tests that PostgreSQL reads as calls of functions. What they test may have
/// operators in it, so an index named after one isn't read.
const NAMED_TESTS: [&[&str]; 6] = [
    &["OVERLAPS"],
    &["IS", "NORMALIZED"],
    &["IS", "NFC", "NORMALIZED"],
    &["IS", "NFD", "NORMALIZED"],
    &["IS", "NFKC", "NORMALIZED"],
    &["IS", "NFKD", "NORMALIZED"],
];

/// How deep parentheses and `CASE` can nest in what is labelled. Each level is
/// one of the stack.
const MOST_NESTED: usize = 64;

/// Whether the bare word `word` names nothing.
fn is_reserved(word: &str) -> bool {
    has(RESERVED, word)
}

/// What an expression is called, and how firmly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Label {
    /// Nothing.
    None,
    /// After a type, or a `CASE`, until an outer cast says otherwise.
    Type(String),
    /// After a column, field or function.
    Name(String),
}

impl Label {
    fn name(name: &str) -> Self {
        Self::Name(name.to_owned())
    }

    /// The label itself, however firm.
    pub(super) fn into_name(self) -> Option<String> {
        match self {
            Self::None => None,
            Self::Type(name) | Self::Name(name) => Some(name),
        }
    }

    /// The label of this cast to `ty`.
    fn cast(self, ty: &DataType) -> Self {
        match self {
            Self::Name(_) => self,
            Self::None | Self::Type(_) => Self::Type(ty.catalog_name().to_owned()),
        }
    }
}

impl Cursor<'_> {
    /// What the expression up to the end is called.
    pub(super) fn label(self) -> Read<String> {
        Ok(self
            .figured()?
            .into_name()
            .unwrap_or_else(|| "expr".to_owned()))
    }

    /// The column the expression up to the end is, in parentheses or with a
    /// collation at most.
    pub(super) fn only_column(mut self) -> Option<String> {
        let column = if self.peek() == Some(&Token::LParen) {
            self.parens().ok()?.only_column()?
        } else if self.word_ahead(0).is_some_and(is_reserved) {
            return None;
        } else {
            self.dotted().ok()?.pop()?
        };

        self.collation().ok()?;

        self.is_done().then_some(column)
    }

    /// The label of the expression up to the end. Only what binds closer than
    /// any operator keeps that of its operand.
    ///
    /// What nests too deep to look into has a label that isn't known.
    pub(super) fn figured(mut self) -> Read<Label> {
        if self.nests_beyond(MOST_NESTED) {
            return Err(Unread);
        }

        let mut label = self.operand()?;

        loop {
            if self.eat(&["AT", "TIME", "ZONE"]) {
                self.operand()?;
            } else if !self.eat(&["AT", "LOCAL"]) {
                break;
            }

            label = Label::name("timezone");
        }

        if self.is_done() {
            return Ok(label);
        }

        while !self.is_done() {
            if NAMED_TESTS.iter().any(|test| self.is(test)) {
                return Err(Unread);
            }

            self.at += 1;
        }

        Ok(Label::None)
    }

    /// Whether parentheses and `CASE` nest deeper than `most` levels up to the
    /// end.
    fn nests_beyond(mut self, most: usize) -> bool {
        let mut depth = 0_usize;

        while !self.is_done() {
            if self.peek() == Some(&Token::LParen) || self.is(&["CASE"]) {
                depth += 1;
            } else if self.peek() == Some(&Token::RParen) || self.is(&["END"]) {
                depth = depth.saturating_sub(1);
            }

            if depth > most {
                return true;
            }

            self.at += 1;
        }

        false
    }

    /// The label of the operand here, with the casts, subscripts, fields and
    /// collations after it.
    fn operand(&mut self) -> Read<Label> {
        let mut label = self.bare_operand()?;

        loop {
            if self.eat_token(&Token::DoubleColon) {
                label = label.cast(&self.data_type()?);
            } else if self.eat_token(&Token::Period) {
                label = Label::Name(self.ident()?);
            } else if self.peek() == Some(&Token::LBracket) {
                self.skip_item()?;
            } else if self.is(&["COLLATE"]) {
                self.collation()?;
            } else {
                return Ok(label);
            }
        }
    }

    fn bare_operand(&mut self) -> Read<Label> {
        let called = self.ahead(1) == Some(&Token::LParen);

        if self.peek() == Some(&Token::LParen) {
            let inner = self.parens()?;

            if inner.holds_query() {
                return inner.first_output().map(Label::Name).ok_or(Unread);
            }

            return match inner.items()?.as_slice() {
                [only] => only.figured(),
                _ => Ok(Label::name("row")),
            };
        }

        if self.is(&["CASE"]) {
            return self.case();
        }

        if self.is(&["CAST"]) && called {
            let (value, ty) = self.cast()?;

            return Ok(value.figured()?.cast(&ty));
        }

        if self.is(&["TRIM"]) && called {
            self.at += 1;

            let side = self.parens()?;

            return Ok(Label::name(if side.is(&["LEADING"]) {
                "ltrim"
            } else if side.is(&["TRAILING"]) {
                "rtrim"
            } else {
                "btrim"
            }));
        }

        if self.eat(&["COLLATION", "FOR"]) {
            self.skip_parens()?;

            return Ok(Label::name("pg_collation_for"));
        }

        if self.eat(&["ARRAY"]) {
            self.skip_item()?;

            return Ok(Label::name("array"));
        }

        if let Some(ty) = self.typed_literal() {
            return Ok(Label::None.cast(&ty));
        }

        let named = self.is_known_value() && !self.is_any(&["NULL", "TRUE", "FALSE"]);

        if !matches!(self.peek(), Some(Token::Word(_)))
            || !named && self.word_ahead(0).is_some_and(is_reserved)
        {
            self.skip_item()?;

            return Ok(Label::None);
        }

        let name = self.name()?.name;

        self.skip_parens()?;
        self.call_clauses()?;

        Ok(Label::Name(name))
    }

    /// Passes what can follow the arguments of an aggregate or a window
    /// function.
    fn call_clauses(&mut self) -> Read<()> {
        loop {
            if self.eat_any(&["FILTER", "OVER"]) || self.eat(&["WITHIN", "GROUP"]) {
                self.skip_item()?;
            } else if !self.eat(&["IGNORE", "NULLS"]) && !self.eat(&["RESPECT", "NULLS"]) {
                return Ok(());
            }
        }
    }

    /// `CAST (value AS type)`, which comes next: the value and the type.
    pub(super) fn cast(&mut self) -> Read<(Self, DataType)> {
        self.at += 1;

        let mut within = self.parens()?;
        let start = within.at;

        within.expression(|cursor| cursor.is(&["AS"]))?;

        let value = within.slice(start, within.at);

        within.expect(&["AS"])?;

        let ty = within.data_type()?;

        within.finish()?;

        Ok((value, ty))
    }

    /// Passes a string with its type before it, such as `date '2026-12-22'`.
    fn typed_literal(&mut self) -> Option<DataType> {
        let mut literal = *self;
        let ty = literal.data_type().ok()?;

        literal.string().ok()?;

        while literal.eat_any(&INTERVAL_FIELDS) || literal.eat(&["TO"]) {}

        *self = literal;

        Some(ty)
    }

    /// The label of the `CASE` that comes next: that of its `ELSE` if it has a
    /// firm one.
    fn case(&mut self) -> Read<Label> {
        let mut depth = 0_usize;
        let mut otherwise = None;

        loop {
            if self.is(&["CASE"]) {
                depth += 1;
            } else if self.is(&["ELSE"]) && depth == 1 {
                otherwise = Some(self.at + 1);
            } else if self.is(&["END"]) {
                depth -= 1;
            }

            if depth == 0 {
                break;
            }

            self.skip_item()?;

            if self.eat_token(&Token::Period) {
                self.next()?;
            }
        }

        let label = match otherwise {
            Some(start) => self.slice(start, self.at).figured()?,
            None => Label::None,
        };

        self.at += 1;

        Ok(match label {
            Label::Name(_) => label,
            Label::None | Label::Type(_) => Label::Type("case".to_owned()),
        })
    }
}
