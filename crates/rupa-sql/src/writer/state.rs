//! The [`Writer`] and what it keeps while it writes a statement.

use rupa_core::ir::{Binding, ColumnRef, TableRef};
use rupa_core::{Dialect, Value};

use super::{DdlMode, Syntax};
use crate::Keep;

/// Maximum nesting of DSL lowerings (a lowering may produce further DSL
/// calls). Rendering past it fails; checksums of DSL calls stop at the same
/// depth, so both agree on what a call renders as.
pub const MAX_LOWERING_DEPTH: usize = 32;

/// Renders one statement into SQL text and its bound parameters.
pub(crate) struct Writer<'a> {
    pub(super) dialect: &'a dyn Dialect,
    pub(super) syntax: &'a dyn Syntax,
    pub(super) sql: String,
    pub(super) params: Vec<Value>,
    /// When recording: the address of the IR value behind each placeholder,
    /// so the render cache can rebind fresh values to cached SQL.
    pub(super) sources: Option<Vec<*const Value>>,
    /// When preparing a statement built once: what each placeholder binds,
    /// a slot or a value of the statement, in place of `params`.
    pub(super) bindings: Option<Vec<Binding>>,
    pub(super) lowering_depth: usize,
    /// Row sources of the statement being rendered; a column naming any
    /// other source is an error.
    pub(super) source_count: usize,
    /// Whether columns are qualified by their source's alias (joins).
    pub(super) qualify: bool,
    /// The alias number of the statement's first source, when its sources
    /// have aliases (`"t<n>"`): a join, or a statement a correlated
    /// subquery reads.
    pub(super) alias: Option<u16>,
    /// The alias number the next statement given aliases starts at: one
    /// counter per render, so every alias in the tree is distinct.
    pub(super) next_alias: u16,
    /// The statements a subquery being written is nested in, innermost
    /// last: what a column with a `depth` above 0 reads.
    pub(super) enclosing: Vec<Enclosing>,
    /// Set while writing an update or delete on a dialect whose subqueries
    /// may not read the statement's target table (MySQL): that table.
    pub(super) write_target: Option<TableRef>,
    /// Set when rendering an expression of a schema object: values are
    /// written inline and the expression is restricted.
    pub(super) ddl: Option<DdlMode<'a>>,
    /// Set while writing an upsert's assignments: what qualifies the quoted
    /// column of an `excluded(..)` (`EXCLUDED`, or MySQL's row alias).
    pub(super) excluded: Option<&'static str>,
    /// Set while writing an upsert's assignments: the name that qualifies
    /// the existing row's columns (the target's alias, or MySQL's table
    /// name), which would otherwise be ambiguous with the proposed row's.
    pub(super) existing: Option<&'static str>,
    /// Set while writing a `HAVING` outside its aggregates, where the
    /// dialect doesn't read determined columns as they are: the columns to
    /// write as `MIN(..)`.
    pub(super) determined: Vec<ColumnRef>,
    /// [`Keep::Once`] once the SQL holds text made at run time, at any depth.
    pub(super) keep: Keep,
}

/// The column rendering of a statement a subquery is nested in.
pub(super) struct Frame {
    pub(super) source_count: usize,
    pub(super) qualify: bool,
    pub(super) alias: Option<u16>,
    pub(super) existing: Option<&'static str>,
    pub(super) determined: Vec<ColumnRef>,
}

/// A statement a subquery is nested in, as its outer columns read it.
#[derive(Clone, Copy)]
pub(super) struct Enclosing {
    pub(super) alias: Option<u16>,
    pub(super) source_count: usize,
}

impl<'a> Writer<'a> {
    pub(crate) fn new(dialect: &'a dyn Dialect, syntax: &'a dyn Syntax) -> Self {
        Self {
            dialect,
            syntax,
            sql: String::new(),
            params: Vec::new(),
            sources: None,
            bindings: None,
            lowering_depth: 0,
            source_count: 1,
            qualify: false,
            alias: None,
            next_alias: 0,
            enclosing: Vec::new(),
            write_target: None,
            ddl: None,
            excluded: None,
            existing: None,
            determined: Vec::new(),
            keep: Keep::Cached,
        }
    }
}
