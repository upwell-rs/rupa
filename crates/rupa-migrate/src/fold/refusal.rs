//! Where in a script a refused statement is: [`SqlStatement`], and the
//! [`Refusal`] that carries it out of a step.

use super::FoldErrorKind;

/// A statement of SQL that can't be folded.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqlStatement {
    /// The line it starts on: of the file for a script given to
    /// [`Folder::script`](crate::Folder::script), else of the step's SQL. The
    /// first line is 1.
    pub line: u32,
    /// Its text.
    pub text: String,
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
