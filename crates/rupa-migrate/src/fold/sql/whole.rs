//! `ALTER TABLE` as MySQL runs it: as one change of the whole table, whose
//! clauses call its columns and keys what they were called before it.

use super::change::{ColumnEdit, NewColumn, NewKey};
use crate::DatabaseIndexPart;
use crate::fold::names::Qualified;

/// What a statement changes of a table. What it holds is done in the order of
/// the fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) struct TableChange {
    pub(super) name: Qualified,
    /// The keys and checks to drop.
    pub(super) drops: Vec<DroppedKey>,
    pub(super) columns: Vec<ColumnChange>,
    /// Whether the text columns change their character set, which may give
    /// them another type.
    pub(super) converts: bool,
    /// The indexes to rename, from one name to another.
    pub(super) renames: Vec<(String, String)>,
    pub(super) keys: Vec<NewKey>,
    /// The new comment of the table, or `None` within for none.
    pub(super) comment: Option<Option<String>>,
    pub(super) to: Option<Qualified>,
}

impl TableChange {
    /// No change yet of the table `name`.
    pub(super) const fn new(name: Qualified) -> Self {
        Self {
            name,
            drops: Vec::new(),
            columns: Vec::new(),
            converts: false,
            renames: Vec::new(),
            keys: Vec::new(),
            comment: None,
            to: None,
        }
    }
}

/// A key or check to drop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) enum DroppedKey {
    Primary,
    Index(String),
    Foreign(String),
    Check(String),
    /// Whichever of them has the name.
    Constraint(String),
}

/// A change of one column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) enum ColumnChange {
    Add {
        column: NewColumn,
        /// Where it goes; `None` for the end.
        place: Option<ColumnPlace>,
    },
    Drop(String),
    Rename {
        from: String,
        to: String,
    },
    /// The column `from` is `column` from now on, and nothing of what it was.
    Restate {
        from: String,
        column: NewColumn,
        /// Where it goes; `None` if it stays where it is.
        place: Option<ColumnPlace>,
    },
    Edit {
        name: String,
        edit: ColumnEdit,
    },
}

/// Where a column goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) enum ColumnPlace {
    First,
    After(String),
}

/// An index a statement makes with its table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) struct IndexKey {
    pub(super) unique: bool,
    pub(super) parts: Vec<DatabaseIndexPart>,
    /// The columns of it no foreign key can use, as they are in descending
    /// order or of a full-text index.
    pub(super) unserving: Vec<String>,
}

/// A table to create as `like` is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) struct CopiedTable {
    pub(super) name: Qualified,
    pub(super) if_not_exists: bool,
    pub(super) like: Qualified,
    pub(super) docs: Option<String>,
}
