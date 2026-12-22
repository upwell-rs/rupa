//! A statement as tokens that know where in the script they are, and the
//! `--` comments between them.

use std::borrow::Cow;
use std::ops::Range;

use rupa_sql::script::{self, Grammar, TokenKind};
use sqlparser::dialect::Dialect;
use sqlparser::tokenizer::{Location, Token, Tokenizer, TokenizerError};

/// One statement of a script.
#[derive(Debug)]
pub(super) struct Statement<'s> {
    /// The script.
    pub(super) script: &'s str,
    /// Its tokens, without spaces and comments.
    pub(super) tokens: Vec<Lexeme>,
    pub(super) comments: Vec<LineComment>,
}

/// A token and where it is.
#[derive(Debug)]
pub(super) struct Lexeme {
    pub(super) token: Token,
    /// Its bytes in the script.
    pub(super) range: Range<usize>,
    /// The line it starts on, from 0.
    pub(super) line: usize,
    /// The line it ends on.
    pub(super) end_line: usize,
}

/// A `--` comment.
#[derive(Debug)]
pub(super) struct LineComment {
    pub(super) text: String,
    /// The line it is on, from 0.
    pub(super) line: usize,
    /// Whether nothing else is on the line.
    pub(super) alone: bool,
    /// How many tokens of the statement come before it.
    pub(super) after: usize,
}

/// Where each line of a script starts.
pub(super) struct Lines(Vec<usize>);

impl Lines {
    pub(super) fn of(script: &str) -> Self {
        let breaks = script.match_indices('\n').map(|(at, _)| at + 1);

        Self(std::iter::once(0).chain(breaks).collect())
    }

    /// The line of the byte `at`, from 0.
    pub(super) fn line(&self, at: usize) -> usize {
        self.0.partition_point(|&start| start <= at) - 1
    }

    /// The text of `script` on the line `line` up to the byte `at`.
    fn before<'s>(&self, script: &'s str, line: usize, at: usize) -> &'s str {
        &script[self.0[line]..at]
    }
}

impl<'s> Statement<'s> {
    /// The statement at `range` of `script`, in the tokens of `dialect`, whose
    /// comments are those of `grammar`: `sqlparser` takes the start of one
    /// after an operator as part of that.
    pub(super) fn read(
        script: &'s str,
        lines: &Lines,
        range: Range<usize>,
        dialect: &dyn Dialect,
        grammar: Grammar,
    ) -> Result<Self, TokenizerError> {
        let text = &script[range.clone()];
        let mut positions = Positions::new(text, range.start);
        let comments: Vec<_> = script::Tokens::new(text, grammar)
            .map_while(Result::ok)
            .filter(|token| token.kind() == TokenKind::Comment)
            .collect();
        let mut statement = Self {
            script,
            tokens: Vec::new(),
            comments: Vec::new(),
        };

        for spanned in
            Tokenizer::new(dialect, &blanked(text, &comments)).tokenize_with_location()?
        {
            let start = positions.at(spanned.span.start);
            let end = positions.at(spanned.span.end);

            if !matches!(spanned.token, Token::Whitespace(_) | Token::EOF) {
                statement.tokens.push(Lexeme {
                    token: spanned.token,
                    range: start..end,
                    line: lines.line(start),
                    end_line: lines.line(end.saturating_sub(1).max(start)),
                });
            }
        }

        for comment in comments {
            if let Some(text) = comment.text().strip_prefix("--") {
                let start = range.start + comment.at();
                let line = lines.line(start);

                statement.comments.push(LineComment {
                    text: text.to_owned(),
                    line,
                    alone: lines.before(script, line, start).trim().is_empty(),
                    after: statement
                        .tokens
                        .partition_point(|own| own.range.start < start),
                });
            }
        }

        statement.tail(range.end);

        Ok(statement)
    }

    /// Takes the comment after the statement's `;` on its last line, which
    /// the script's split leaves to the next statement.
    fn tail(&mut self, end: usize) {
        let line = self.script[end..].lines().next().unwrap_or_default();
        let comment = line
            .trim_start()
            .strip_prefix(';')
            .and_then(|rest| rest.trim_start().strip_prefix("--"));

        if let (Some(comment), Some(last)) = (comment, self.tokens.last()) {
            self.comments.push(LineComment {
                text: comment.to_owned(),
                line: last.end_line,
                alone: false,
                after: self.tokens.len(),
            });
        }
    }

    /// The script from the token `from` up to the token `to`.
    pub(super) fn text(&self, from: usize, to: usize) -> &'s str {
        match self.tokens.get(from..to) {
            Some([first, .., last]) => &self.script[first.range.start..last.range.end],
            Some([only]) => &self.script[only.range.clone()],
            _ => "",
        }
    }

    /// Whether a word of the statement, or a string or body in it, holds
    /// `word`, which is in lower case.
    pub(super) fn mentions(&self, word: &str) -> bool {
        self.tokens.iter().any(|own| {
            self.script[own.range.clone()]
                .to_ascii_lowercase()
                .contains(word)
        })
    }
}

/// `text` with a space for each character of `comments`, apart from line
/// breaks, so that every token stays on its line and column.
fn blanked<'t>(text: &'t str, comments: &[script::Token<'_>]) -> Cow<'t, str> {
    if comments.is_empty() {
        return Cow::Borrowed(text);
    }

    let mut blanked = String::with_capacity(text.len());
    let mut copied = 0;

    for comment in comments {
        blanked.push_str(&text[copied..comment.at()]);
        blanked.extend(
            comment
                .text()
                .chars()
                .map(|c| if c == '\n' { c } else { ' ' }),
        );
        copied = comment.range().end;
    }

    blanked.push_str(&text[copied..]);

    Cow::Owned(blanked)
}

/// Turns the lines and columns of ascending locations into bytes.
struct Positions<'s> {
    rest: std::str::Chars<'s>,
    base: usize,
    len: usize,
    line: u64,
    column: u64,
}

impl<'s> Positions<'s> {
    fn new(text: &'s str, base: usize) -> Self {
        Self {
            rest: text.chars(),
            base,
            len: text.len(),
            line: 1,
            column: 1,
        }
    }

    /// The byte in the script of `location`, which is no earlier than the
    /// last one asked for.
    fn at(&mut self, location: Location) -> usize {
        while (self.line, self.column) < (location.line, location.column) {
            match self.rest.next() {
                Some('\n') => {
                    self.line += 1;
                    self.column = 1;
                }
                Some(_) => self.column += 1,
                None => break,
            }
        }

        self.base + self.len - self.rest.as_str().len()
    }
}
