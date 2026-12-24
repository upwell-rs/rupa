//! Renders [`rupa_core::schema`] operations to one DDL script each.
//!
//! What a dialect cannot express is a [`SchemaError`], never a silent
//! rewrite: SQLite cannot add a `NOT NULL` column without a default, MySQL
//! cannot key unbounded text, and identity columns follow each dialect's
//! rules. Operations that need a table rebuild on SQLite are not offered:
//! constraints are created with their table there, never added or dropped.
//!
//! Checks that need column types or names are made where the operation
//! carries them: `CREATE TABLE`, `ADD COLUMN` and `CREATE INDEX`, whose
//! columns and kind are typed. Expressions (index parts and predicates) are
//! written in DDL mode: no bound parameters, checked literals, and only what
//! a schema object may hold ([`ExprRefusal`]). A foreign key into an existing
//! table names columns without types, so an unknown column is rejected by the
//! server.
//!
//! An operation is one statement, except where PostgreSQL stores a comment:
//! it has no comment clause, so a `COMMENT ON` statement follows the one that
//! creates the commented table or column. SQLite stores no comments, so an
//! operation that only changes one renders as an SQL comment there. Only
//! PostgreSQL has types of one's own: elsewhere a type's step renders as
//! nothing.

mod column;
mod comment;
mod constraint;
mod custom;
mod error;
mod expr;
mod fold;
mod index;
pub(crate) mod literal;
mod now;
mod render;
mod table;
mod type_steps;
mod types;

#[doc(hidden)]
pub use custom::{CurrentType, CurrentTypes};
pub use error::{
    ConstraintChange, ExprRefusal, IndexRefusal, LabelRefusal, SchemaError, Uncreatable,
};
#[doc(hidden)]
pub use fold::{
    IndexKeyPart, IndexKeyPartKind, IndexKeyText, column_type_name, expression_text, index_key_text,
};
pub use render::render_schema;
#[doc(hidden)]
pub use render::render_schema_with;

#[cfg(test)]
mod tests;
