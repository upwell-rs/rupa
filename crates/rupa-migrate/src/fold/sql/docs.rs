//! The `--` comments that document a table, a type or a column.

use super::statement::{LineComment, Statement};
use sqlparser::tokenizer::Token;

impl Statement<'_> {
    /// Forgets the `--` lines the script starts with, which are the header of
    /// the migration.
    pub(super) fn drop_header(&mut self) {
        let mut line = 0;

        self.comments.retain(|comment| {
            let header = comment.alone && comment.line == line;

            line += usize::from(header);

            !header
        });
    }

    /// The `--` lines directly above the token `at`.
    pub(super) fn above(&self, at: usize) -> Option<String> {
        joined(self.lines_above(at))
    }

    /// The `--` lines directly above the item whose tokens go from `from` up
    /// to `to`, and the comment after it on its last line.
    pub(super) fn around(&self, from: usize, to: usize) -> Option<String> {
        let last = to.checked_sub(1).and_then(|at| self.tokens.get(at))?;
        let comma = self
            .tokens
            .get(to)
            .is_some_and(|next| next.token == Token::Comma);
        let beside = self.comments.iter().find(|comment| {
            comment.line == last.end_line
                && !comment.alone
                && (comment.after == to || (comma && comment.after == to + 1))
        });
        let mut lines = self.lines_above(from);

        lines.extend(beside);

        joined(lines)
    }

    /// The lines directly above the token `at`, if what it starts is the first
    /// on its line. A comma or parenthesis may stand before it.
    fn lines_above(&self, at: usize) -> Vec<&LineComment> {
        let Some(first) = self.tokens.get(at) else {
            return Vec::new();
        };
        let before = self.tokens[..at]
            .iter()
            .rev()
            .take_while(|own| own.end_line == first.line)
            .find(|own| !matches!(own.token, Token::Comma | Token::LParen));

        if before.is_some() {
            return Vec::new();
        }

        let mut wanted = first.line;
        let mut found: Vec<_> = self
            .comments
            .iter()
            .rev()
            .filter(|comment| comment.alone && comment.line < first.line)
            .take_while(|comment| {
                let next = comment.line + 1 == wanted;

                wanted = comment.line;

                next
            })
            .collect();

        found.reverse();

        found
    }
}

/// The text of `lines`, one per line; `None` if there is none.
fn joined<'c>(lines: impl IntoIterator<Item = &'c LineComment>) -> Option<String> {
    let texts: Vec<&str> = lines
        .into_iter()
        .map(|comment| {
            let text = comment.text.trim_end();

            text.strip_prefix(' ').unwrap_or(text)
        })
        .collect();
    let text = texts.join("\n");

    (!text.trim().is_empty()).then_some(text)
}
