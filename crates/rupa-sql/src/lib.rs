//! Renders [`rupa_core::ir`] statements to SQL text plus bound parameters.
//!
//! Values are never interpolated: every [`Value`] becomes a placeholder and an
//! entry in [`Rendered::params`]. The text the renderer writes besides
//! keywords is `&'static str` from the IR (identifiers, operators, function
//! names, JSON keys, raw fragments). Identifiers are quoted, and operator and
//! function names are checked against a conservative character set.
//!
//! Raw SQL is the one exception: it may hold a name chosen at run time
//! ([`RawBuilder::ident`](rupa_core::builder::RawBuilder::ident)), which is
//! checked and quoted, and SQL made at run time
//! ([`RawBuilder::sql_unchecked`](rupa_core::builder::RawBuilder::sql_unchecked)),
//! which is written as it is. SQL holding either is never cached.
//!
//! DSL calls are lowered here, with the target dialect, so a statement stays
//! dialect-free until this point.
//!
//! [`render`] renders every time. Drivers call [`render_cached`] instead,
//! which reuses the SQL of earlier statements with the same *shape* (never
//! the same values; see [`cache`]).

#![warn(missing_docs)]

use rupa_core::ir::{SourceId, Statement, TableRef, TxStatement};
use rupa_core::prepared::Prepared;
use rupa_core::{
    ConflictError, Dialect, DialectId, DslError, KeyError, Query, SourceError, SqlType, Value,
};

pub mod cache;
#[doc(hidden)]
pub mod cursor;
pub mod ddl;
mod driver_error;
pub mod error_kind;
mod mysql;
mod postgres;
pub mod script;
mod sqlite;
#[cfg(test)]
mod test_types;
#[doc(hidden)]
pub mod wire;
mod writer;

pub use cache::{CacheStats, CachedSql, Keep, RenderCache, render_cache, render_cached};
pub use ddl::{
    ConstraintChange, ExprRefusal, IndexRefusal, LabelRefusal, SchemaError, Uncreatable,
    render_schema,
};
pub use writer::MAX_LOWERING_DEPTH;

/// SQL text and its parameters, in placeholder order.
#[derive(Debug, Clone, PartialEq)]
pub struct Rendered {
    /// The SQL text, with the dialect's placeholders (`$1`, `?`).
    pub sql: String,
    /// The values to bind, in placeholder order.
    pub params: Vec<Value>,
}

/// Why a statement could not be rendered.
#[derive(Debug, Clone, thiserror::Error)]
#[must_use]
#[non_exhaustive]
pub enum RenderError {
    /// No renderer exists yet for this dialect.
    #[error("no SQL renderer for dialect {0:?}")]
    UnsupportedDialect(DialectId),
    /// A DSL function failed to lower (including "unsupported on this dialect").
    #[error(transparent)]
    Dsl(#[from] DslError),
    /// The statement needs a capability the dialect lacks (e.g. `RETURNING`).
    #[error("dialect does not support {0:?}")]
    UnsupportedCapability(rupa_core::Capability),
    /// A transaction access this renderer does not know, from a newer
    /// `rupa-core`. It is refused rather than begun as a plain transaction.
    #[error("dialect does not support the transaction access {0:?}")]
    UnsupportedTxAccess(rupa_core::ir::TxAccess),
    /// A security-context key that is not a valid setting name.
    #[error("invalid security context key {0:?}")]
    InvalidSecurityKey(String),
    /// A name given to [`RawBuilder::ident`](rupa_core::builder::RawBuilder::ident)
    /// that no dialect can quote.
    #[error("invalid identifier {0:?}: a name cannot be empty or contain NUL")]
    InvalidIdentifier(String),
    /// An `INSERT` with no rows.
    #[error("INSERT without rows")]
    EmptyInsert,
    /// An `UPDATE` with no assignments.
    #[error("UPDATE without assignments")]
    EmptyUpdate,
    /// An operator or function name outside the allowed character set.
    #[error("invalid operator or function name `{0}`")]
    InvalidToken(&'static str),
    /// A JSON path key the dialect cannot express safely.
    #[error("invalid JSON path key {0:?}")]
    InvalidJsonKey(&'static str),
    /// DSL lowering nested deeper than the renderer allows (likely a lowering cycle).
    #[error("expression nesting too deep")]
    TooDeep,
    /// A column names a row source the statement doesn't have (e.g. a joined
    /// source in an `UPDATE` filter).
    #[error("column refers to row source {} the statement doesn't have", .0.0)]
    UnknownSource(SourceId),
    /// More joined sources than a `SourceId` can number.
    #[error("too many joined sources")]
    TooManySources,
    /// A cast the dialect cannot write exactly.
    #[error("{dialect:?} cannot cast to {ty:?}: {reason}")]
    UnsupportedCast {
        /// The target type.
        ty: SqlType,
        /// The dialect.
        dialect: DialectId,
        /// Why the dialect cannot.
        reason: &'static str,
    },
    /// An upsert the dialect cannot run as written.
    #[error(transparent)]
    Conflict(#[from] ConflictError),
    /// A by-id key cannot identify a row of its id type; the query is
    /// [refused](Query::refused).
    #[error(transparent)]
    Key(KeyError),
    /// A schema operation the dialect cannot express. Boxed so driver errors,
    /// which embed render errors, stay small.
    #[error(transparent)]
    Schema(Box<SchemaError>),
    /// A subquery the dialect cannot run as written; nothing was rendered.
    #[error("{dialect:?} cannot run this subquery: {refusal}")]
    Subquery {
        /// The dialect.
        dialect: DialectId,
        /// Why.
        refusal: SubqueryRefusal,
    },
    /// A parameter slot ([`ExprNode::Param`](rupa_core::ir::ExprNode::Param))
    /// in a statement rendered without the values bound to it.
    #[error("parameter slot {} has no value bound to it", .0.0)]
    UnboundSlot(rupa_core::ir::Slot),
    /// A column of a table other than the row source it names
    /// ([`Statement::check_sources`]); nothing was rendered or sent. Boxed
    /// like [`Schema`](Self::Schema).
    #[error(transparent)]
    Source(Box<SourceError>),
}

/// Why a dialect cannot run a subquery ([`RenderError::Subquery`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum SubqueryRefusal {
    /// A scalar subquery that may yield more than one row, on SQLite: it
    /// reads the first row where the standard, PostgreSQL and MySQL fail.
    #[error(
        "a scalar subquery may yield more than one row, and SQLite would read the first instead of failing; select an aggregate, filter on the whole primary key, or limit it to one row"
    )]
    ScalarRows,
    /// A correlated subquery of an `UPDATE` or `DELETE` that reads the
    /// target table, on MySQL: MySQL refuses it as written (error 1093), and
    /// as a derived table it yields wrong rows, so it has no form MySQL
    /// runs correctly. An uncorrelated one is written as a derived table.
    #[error(
        "a correlated subquery of an UPDATE or DELETE reads its target table `{table}`, which MySQL cannot run (error 1093)"
    )]
    CorrelatedWriteTarget {
        /// The target table.
        table: TableRef,
    },
    /// A nested statement other than a select or raw SQL.
    #[error("a subquery is a select or raw SQL, not {statement}")]
    Statement {
        /// The statement's kind.
        statement: &'static str,
    },
}

impl From<SchemaError> for RenderError {
    fn from(error: SchemaError) -> Self {
        Self::Schema(Box::new(error))
    }
}

impl From<SourceError> for RenderError {
    fn from(error: SourceError) -> Self {
        Self::Source(Box::new(error))
    }
}

fn syntax_for(dialect: &dyn Dialect) -> Result<&'static dyn writer::Syntax, RenderError> {
    Ok(match dialect.id() {
        DialectId::Postgres => &postgres::Postgres,
        DialectId::MySql => &mysql::MySql,
        DialectId::Sqlite => &sqlite::Sqlite,
        other => return Err(RenderError::UnsupportedDialect(other)),
    })
}

/// Renders a statement for `dialect`. A column of a table other than the row
/// source it names fails with [`RenderError::Source`]
/// ([`Statement::check_sources`]).
pub fn render(statement: &Statement, dialect: &dyn Dialect) -> Result<Rendered, RenderError> {
    statement.check_sources()?;

    writer::Writer::new(dialect, syntax_for(dialect)?).statement(statement)
}

/// Renders a statement built once ([`StaticQuery`](rupa_core::prepared::StaticQuery))
/// for `dialect`, for every call of it: each parameter slot becomes a
/// placeholder, and [`Prepared::values`] binds a call's values to them,
/// borrowed. What drivers that bind values separately render
/// [`Bound`](rupa_core::prepared::Bound) statements with, once per dialect.
pub fn prepare(statement: &Statement, dialect: &dyn Dialect) -> Result<Prepared, RenderError> {
    statement.check_sources()?;

    let (sql, bindings, keep) =
        writer::Writer::new(dialect, syntax_for(dialect)?).prepare(statement)?;
    let prepared = Prepared::new(sql, bindings);

    Ok(match keep {
        Keep::Cached => prepared.fixed_text(),
        Keep::Once => prepared,
    })
}

/// Renders a query's statement for `dialect`. A [refused](Query::refused)
/// query fails with [`RenderError::Key`].
pub fn render_query<R>(query: &Query<R>, dialect: &dyn Dialect) -> Result<Rendered, RenderError> {
    if let Some(error) = query.refused() {
        return Err(RenderError::Key(error.clone()));
    }

    render(query.statement(), dialect)
}

/// Renders a transaction control statement for `dialect`. The result may hold
/// several statements; drivers send it with their simple-query path.
pub fn render_tx(statement: &TxStatement, dialect: &dyn Dialect) -> Result<String, RenderError> {
    syntax_for(dialect)?.tx(statement)
}

/// Paths used by [`driver_error!`]'s output. Not public API.
#[doc(hidden)]
pub mod __private {
    pub use rupa_core;
}
