//! Dialect-free schema operations (DDL).
//!
//! Operations are plain data: a migration plan holding them can be inspected,
//! checksummed and rendered for any dialect without a connection. Rendering
//! lives in `rupa-sql`, which rejects what a dialect cannot express instead
//! of approximating it.
//!
//! Like the query IR, every identifier and SQL fragment is `&'static str`:
//! author-controlled source text, never runtime input. Default values are the
//! only data, and renderers write them as checked literals.
//!
//! Definitions can be written from literals ([`Table::named`],
//! [`ColumnDef::new`]) or derived from entities ([`Table::of`],
//! [`ColumnDef::of`]), and adjusted afterwards.

mod build;
mod column_kind;
mod constraint;
mod expr;
mod index;
mod op;
mod table;
mod types;

pub use crate::column::Reference;
pub use build::column;
pub use column_kind::{ColumnKind, ColumnSpec, TypeSupport};
pub use constraint::{Check, Constraint, ConstraintKind, Unique, UniqueBuilder};
pub use expr::DdlExpr;
pub use index::{
    BTree, ClassSupport, ExprResult, Gin, Gist, Hash, Index, IndexBuilder, IndexColumn, IndexExpr,
    IndexKind, IndexMethod, IndexPart, IndexSupport, IndexableBy, IndexableColumn,
    IndexableColumnWith, IndexableExpr, IndexableWith, JsonIndexKind, JsonOpClass, OpClass,
    OperatorClass,
};
pub use op::SchemaOp;
pub use table::{ColumnDef, ColumnDefault, ColumnType, ForeignKey, ReferentialAction, Table};
pub use types::{TypeChange, TypeKind, TypeRef, ValuePosition};

#[cfg(test)]
mod tests;
