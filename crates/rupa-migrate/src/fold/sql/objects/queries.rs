//! The columns a query names, as it writes them, and which those are.

use super::links::Depends;
use crate::fold::names::Qualified;

/// One query, as it is written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::fold::sql) struct Query {
    /// The position of the query whose columns it can name too.
    pub(in crate::fold::sql) outer: Option<usize>,
    pub(in crate::fold::sql) sources: Vec<Source>,
    pub(in crate::fold::sql) named: Vec<Reference>,
    /// The columns `USING` joins by, which are one column each.
    pub(in crate::fold::sql) joined: Vec<String>,
    /// Whether it joins by every column that has a namesake.
    pub(in crate::fold::sql) natural: bool,
}

/// Something a query takes rows from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold::sql) struct Source {
    /// What the query calls it.
    pub(in crate::fold::sql) alias: String,
    /// The relation it is; `None` for a query within or a function.
    pub(in crate::fold::sql) relation: Option<Qualified>,
    /// The names an alias gives to its first columns.
    pub(in crate::fold::sql) columns: Vec<String>,
}

/// A column a query names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold::sql) struct Reference {
    /// The name before it.
    pub(in crate::fold::sql) of: Option<Qualified>,
    /// Its own; `None` for all, as `*` says.
    pub(in crate::fold::sql) column: Option<String>,
}

/// A column of a table that something reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold::sql) struct Column {
    pub(in crate::fold::sql) table: Qualified,
    pub(in crate::fold::sql) name: String,
    /// Whether it surely is that of this table.
    pub(in crate::fold::sql) depends: Depends,
}

impl Source {
    /// The relation `name`, by its own name.
    pub(in crate::fold::sql) fn relation(name: Qualified) -> Self {
        Self {
            alias: name.name.clone(),
            relation: Some(name),
            columns: Vec::new(),
        }
    }

    /// A query or function called `alias`.
    pub(in crate::fold::sql) const fn opaque(alias: String) -> Self {
        Self {
            alias,
            relation: None,
            columns: Vec::new(),
        }
    }

    /// Whether `of` before a column means this one.
    pub(in crate::fold::sql) fn is(&self, of: &Qualified) -> bool {
        let schema = self.relation.as_ref().and_then(|own| own.schema.as_ref());

        self.alias == of.name && (of.schema.is_none() || of.schema.as_ref() == schema)
    }
}

impl Reference {
    /// The column `column` where a value goes, without anything before it.
    pub(in crate::fold::sql) const fn value(column: String) -> Self {
        Self {
            of: None,
            column: Some(column),
        }
    }

    /// Every column, or every one of `of`.
    pub(in crate::fold::sql) const fn all(of: Option<Qualified>) -> Self {
        Self { of, column: None }
    }
}
