//! Statement boundaries over the token stream.

use std::ops::Range;

use super::{Grammar, SplitError, Token, TokenKind, Tokens};

/// Leading words that never start a MySQL statement, only continue a
/// `BEGIN … END` or flow-control body that a `;` cut short.
const CONTINUATIONS: [&str; 5] = ["end", "else", "elseif", "until", "when"];

/// A script whose statement boundaries are all known. Borrows the script.
#[derive(Debug, Clone, Copy)]
pub struct Script<'sql> {
    sql: &'sql str,
    grammar: Grammar,
}

impl<'sql> Script<'sql> {
    /// Validates the whole of `sql`, so that nothing is sent from a script
    /// that cannot be split exactly.
    pub fn parse(sql: &'sql str, grammar: Grammar) -> Result<Self, SplitError> {
        Self::parse_with(sql, grammar, |_| Ok::<_, SplitError>(()))
    }

    /// [`parse`](Self::parse), handing every token to `inspect` first, in
    /// order, so callers can refuse statement classes in the same pass.
    pub fn parse_with<E: From<SplitError>>(
        sql: &'sql str,
        grammar: Grammar,
        mut inspect: impl FnMut(&Token<'sql>) -> Result<(), E>,
    ) -> Result<Self, E> {
        let mut boundaries = Boundaries::new(grammar);

        for token in Tokens::new(sql, grammar) {
            let token = token?;

            inspect(&token)?;
            boundaries.token(&token)?;
        }

        Ok(Self { sql, grammar })
    }

    /// The script's source text.
    pub fn as_str(&self) -> &'sql str {
        self.sql
    }

    /// Each statement's text, without its terminator; whitespace and
    /// comments before it are kept, empty and comment-only statements skipped.
    pub fn statements(&self) -> Statements<'sql> {
        Statements {
            sql: self.sql,
            ranges: self.ranges(),
        }
    }

    /// The byte range of each of [`statements`](Self::statements).
    pub fn ranges(&self) -> Ranges<'sql> {
        Ranges {
            tokens: Tokens::new(self.sql, self.grammar),
            boundaries: Boundaries::new(self.grammar),
            len: self.sql.len(),
            done: false,
        }
    }
}

/// The statements of a [`Script`], borrowed from it.
#[derive(Debug, Clone)]
pub struct Statements<'sql> {
    sql: &'sql str,
    ranges: Ranges<'sql>,
}

impl<'sql> Iterator for Statements<'sql> {
    type Item = &'sql str;

    fn next(&mut self) -> Option<&'sql str> {
        self.ranges.next().map(|range| &self.sql[range])
    }
}

/// The byte ranges of a [`Script`]'s statements.
#[derive(Debug, Clone)]
pub struct Ranges<'sql> {
    tokens: Tokens<'sql>,
    boundaries: Boundaries,
    len: usize,
    done: bool,
}

impl Iterator for Ranges<'_> {
    type Item = Range<usize>;

    fn next(&mut self) -> Option<Range<usize>> {
        if self.done {
            return None;
        }

        for token in self.tokens.by_ref() {
            let token = token.expect("Script::parse validated every token");
            let end = self
                .boundaries
                .token(&token)
                .expect("Script::parse validated every boundary");

            if end.is_some() {
                return end;
            }
        }

        self.done = true;

        self.boundaries.finish(self.len)
    }
}

/// Statement assembly and the checks that need more than one token.
#[derive(Debug, Clone)]
struct Boundaries {
    grammar: Grammar,
    begin: usize,
    significant: bool,
    after_begin: bool,
    /// The statement so far is `CREATE`, `CREATE TEMP` or `CREATE TEMPORARY`.
    create: bool,
}

impl Boundaries {
    fn new(grammar: Grammar) -> Self {
        Self {
            grammar,
            begin: 0,
            significant: false,
            after_begin: false,
            create: false,
        }
    }

    /// Takes the next token; returns the statement it ends, if any.
    fn token(&mut self, token: &Token<'_>) -> Result<Option<Range<usize>>, SplitError> {
        match token.kind {
            TokenKind::Terminator => {
                let ended = self.significant.then_some(self.begin..token.at);

                self.begin = token.range().end;
                self.significant = false;
                self.after_begin = false;
                self.create = false;

                return Ok(ended);
            }
            TokenKind::Delimiter => self.begin = token.range().end,
            TokenKind::ClientCommand => return Err(SplitError::ClientCommand(token.at)),
            TokenKind::Word => self.word(token)?,
            _ if token.is_significant() => self.create = false,
            _ => {}
        }

        self.significant |= token.is_significant();

        Ok(None)
    }

    fn word(&mut self, token: &Token<'_>) -> Result<(), SplitError> {
        let word = token.text;

        match self.grammar {
            Grammar::MySql(_)
                if !self.significant
                    && CONTINUATIONS.iter().any(|w| word.eq_ignore_ascii_case(w)) =>
            {
                Err(SplitError::CompoundStatement(token.at))
            }
            Grammar::Postgres => {
                if self.after_begin && word.eq_ignore_ascii_case("atomic") {
                    return Err(SplitError::AtomicBody(token.at));
                }

                self.after_begin = word.eq_ignore_ascii_case("begin");

                Ok(())
            }
            Grammar::Sqlite => {
                if !self.significant {
                    self.create = word.eq_ignore_ascii_case("create");
                } else if self.create {
                    if word.eq_ignore_ascii_case("trigger") {
                        return Err(SplitError::Trigger(token.at));
                    }

                    self.create =
                        word.eq_ignore_ascii_case("temp") || word.eq_ignore_ascii_case("temporary");
                }

                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// The final statement, if it has no terminator.
    fn finish(&self, len: usize) -> Option<Range<usize>> {
        self.significant.then_some(self.begin..len)
    }
}
