//! Where in a script a refused statement is: [`SqlStatement`], and the
//! [`Refusal`] that carries it out of a step.

use std::fmt;

use super::FoldErrorKind;

/// A statement of SQL that can't be folded. Its `Debug` and the `Display` of
/// a [`FoldError`](crate::FoldError) show it without its comments and only up
/// to its first literal, which `***` stands for. If quotes don't match up or
/// touch other text somewhere in the script, they show only `***`.
///
/// Some statements take a secret without quotes. So only those on rows, tables,
/// indexes and views are shown that far, and on PostgreSQL those on types,
/// sequences and schemas too, up to a list of options. A function, a trigger or
/// an extension of PostgreSQL is shown up to its name unless it is dropped, and
/// any other statement only by the keywords it starts with.
#[non_exhaustive]
#[derive(Clone, PartialEq, Eq)]
pub struct SqlStatement {
    /// The line it starts on: of the file for a script given to
    /// [`Folder::script`](crate::Folder::script), else of the step's SQL. The
    /// first line is 1.
    pub line: u32,
    /// Its text as written. It is not redacted, so it may hold secrets.
    pub text: String,
    /// The text as errors show it.
    pub(super) shown: String,
}

impl fmt::Debug for SqlStatement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SqlStatement")
            .field("line", &self.line)
            .field("text", &self.shown)
            .finish_non_exhaustive()
    }
}

/// Why a step can't be folded, and the statement of its SQL that can't.
#[derive(Debug)]
pub(super) struct Refusal<M> {
    pub(super) statement: Option<SqlStatement>,
    pub(super) kind: Box<FoldErrorKind<M>>,
}

impl<M> From<FoldErrorKind<M>> for Refusal<M> {
    fn from(kind: FoldErrorKind<M>) -> Self {
        Self {
            statement: None,
            kind: Box::new(kind),
        }
    }
}
