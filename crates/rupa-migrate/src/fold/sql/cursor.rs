//! Walking the tokens of a statement.

use sqlparser::tokenizer::Token;

use super::super::names::Qualified;
use super::statement::Statement;

/// A part of a statement that isn't what the reader knows how to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Unread;

/// What reading a part of a statement gives.
pub(super) type Read<T> = Result<T, Unread>;

/// The tokens of a statement from one on, up to an end.
#[derive(Debug, Clone, Copy)]
pub(super) struct Cursor<'a> {
    pub(super) statement: &'a Statement<'a>,
    pub(super) at: usize,
    pub(super) end: usize,
}

impl<'a> Cursor<'a> {
    pub(super) fn new(statement: &'a Statement<'a>) -> Self {
        Self {
            statement,
            at: 0,
            end: statement.tokens.len(),
        }
    }

    pub(super) const fn is_done(&self) -> bool {
        self.at >= self.end
    }

    /// The token `ahead` tokens from here.
    pub(super) fn ahead(&self, ahead: usize) -> Option<&'a Token> {
        let at = self.at + ahead;

        (at < self.end).then(|| &self.statement.tokens[at].token)
    }

    pub(super) fn peek(&self) -> Option<&'a Token> {
        self.ahead(0)
    }

    /// The bare word `ahead` tokens from here.
    pub(super) fn word_ahead(&self, ahead: usize) -> Option<&'a str> {
        match self.ahead(ahead)? {
            Token::Word(word) if word.quote_style.is_none() => Some(&word.value),
            _ => None,
        }
    }

    /// Whether the next tokens are the keywords `words`.
    pub(super) fn is(&self, words: &[&str]) -> bool {
        words.iter().enumerate().all(|(ahead, word)| {
            self.word_ahead(ahead)
                .is_some_and(|own| own.eq_ignore_ascii_case(word))
        })
    }

    /// Whether the last tokens are the keywords `words`.
    pub(super) fn ends(&self, words: &[&str]) -> bool {
        let last = Self {
            at: self.end.saturating_sub(words.len()).max(self.at),
            ..*self
        };

        last.is(words)
    }

    /// Whether the next token is one of the keywords `words`.
    pub(super) fn is_any(&self, words: &[&str]) -> bool {
        self.word_ahead(0)
            .is_some_and(|own| words.iter().any(|word| own.eq_ignore_ascii_case(word)))
    }

    /// Passes the keywords `words` if they come next.
    pub(super) fn eat(&mut self, words: &[&str]) -> bool {
        let found = self.is(words);

        if found {
            self.at += words.len();
        }

        found
    }

    /// Passes one of the keywords `words` if it comes next.
    pub(super) fn eat_any(&mut self, words: &[&str]) -> bool {
        let found = self.is_any(words);

        self.at += usize::from(found);

        found
    }

    /// Passes the word of `kinds` that comes next, if one does, and gives its
    /// kind.
    pub(super) fn eat_kind<K: Copy>(&mut self, kinds: &[(&str, K)]) -> Option<K> {
        kinds
            .iter()
            .find(|(word, _)| self.eat(&[word]))
            .map(|&(_, kind)| kind)
    }

    pub(super) fn eat_token(&mut self, token: &Token) -> bool {
        let found = self.peek() == Some(token);

        self.at += usize::from(found);

        found
    }

    pub(super) fn expect(&mut self, words: &[&str]) -> Read<()> {
        self.eat(words).then_some(()).ok_or(Unread)
    }

    /// Refuses what is left.
    pub(super) fn finish(&self) -> Read<()> {
        self.is_done().then_some(()).ok_or(Unread)
    }

    /// The next token, whatever it is.
    pub(super) fn next(&mut self) -> Read<&'a Token> {
        let token = self.peek().ok_or(Unread)?;

        self.at += 1;

        Ok(token)
    }

    /// A string literal, or several written one after another. Without one it
    /// stays where it is.
    pub(super) fn string(&mut self) -> Read<String> {
        let mut text = self.peek().and_then(literal).ok_or(Unread)?.to_owned();

        self.at += 1;

        while let Some(more) = self.peek().and_then(literal) {
            text.push_str(more);
            self.at += 1;
        }

        Ok(text)
    }

    /// The tokens within the parentheses that open here.
    pub(super) fn parens(&mut self) -> Read<Self> {
        if self.peek() != Some(&Token::LParen) {
            return Err(Unread);
        }

        let start = self.at + 1;

        self.skip_item()?;

        Ok(Self {
            at: start,
            end: self.at - 1,
            ..*self
        })
    }

    /// Passes the parentheses that open here, if any do.
    pub(super) fn skip_parens(&mut self) -> Read<()> {
        if self.peek() == Some(&Token::LParen) {
            self.skip_item()?;
        }

        Ok(())
    }

    /// Passes one token, or everything up to the end of the parentheses or
    /// brackets it opens.
    pub(super) fn skip_item(&mut self) -> Read<()> {
        let mut depth = 0_usize;

        loop {
            match self.next()? {
                Token::LParen | Token::LBracket => depth += 1,
                Token::RParen | Token::RBracket => depth = depth.checked_sub(1).ok_or(Unread)?,
                _ => {}
            }

            if depth == 0 {
                return Ok(());
            }
        }
    }

    /// The items between the commas from here to the end.
    pub(super) fn items(mut self) -> Read<Vec<Self>> {
        let mut items = Vec::new();
        let mut start = self.at;

        if self.is_done() {
            return Ok(items);
        }

        while !self.is_done() {
            if self.peek() == Some(&Token::Comma) {
                items.push(self.slice(start, self.at));
                start = self.at + 1;
            }

            self.skip_item()?;
        }

        items.push(self.slice(start, self.end));

        if items.iter().any(Self::is_done) {
            return Err(Unread);
        }

        Ok(items)
    }

    pub(super) const fn slice(&self, at: usize, end: usize) -> Self {
        Self {
            statement: self.statement,
            at,
            end,
        }
    }

    /// The script from the token `from` up to here.
    pub(super) fn text_since(&self, from: usize) -> &'a str {
        self.statement.text(from, self.at)
    }

    /// Passes everything up to the end, or to a keyword outside parentheses
    /// that `stop` picks, and returns its text.
    pub(super) fn expression(&mut self, stop: impl Fn(&Self) -> bool) -> Read<&'a str> {
        let start = self.at;

        while !self.is_done() && (self.at == start || !stop(self)) {
            self.skip_item()?;
        }

        if self.at == start {
            return Err(Unread);
        }

        Ok(self.text_since(start))
    }

    /// The text from here to the end.
    pub(super) fn rest(&self) -> &'a str {
        self.statement.text(self.at, self.end)
    }
}

/// The text of a string literal.
fn literal(token: &Token) -> Option<&str> {
    match token {
        Token::SingleQuotedString(text)
        | Token::DoubleQuotedString(text)
        | Token::EscapedStringLiteral(text)
        | Token::UnicodeStringLiteral(text)
        | Token::NationalStringLiteral(text) => Some(text),
        Token::DollarQuotedString(body) => Some(&body.value),
        _ => None,
    }
}

/// `name` in the schema `schema`.
pub(super) const fn qualified(schema: Option<String>, name: String) -> Qualified {
    Qualified { schema, name }
}
