//! The errors of DDL rendering: [`SchemaError`] and the refusals it carries.

mod refusal;
mod schema;

pub use refusal::{ExprRefusal, IndexRefusal, LabelRefusal, Uncreatable};
pub use schema::{ConstraintChange, SchemaError};
