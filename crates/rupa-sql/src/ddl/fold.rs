//! How a dialect writes a column's type and an index's key, for folding
//! plans into the schema a database would report. Not public API.

use rupa_core::Dialect;
use rupa_core::ir::ExprNode;
use rupa_core::schema::{ColumnDef, Index, IndexPart};

use super::render::Ddl;
use super::types;
use crate::{RenderError, syntax_for};

/// One part of an index key as a dialect writes it. Not public API.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IndexKeyText {
    /// A column, by name.
    Column(&'static str),
    /// An expression, as rupa writes it.
    Expression(String),
}

/// The type `column` is declared with on `dialect`, as `CREATE TABLE` writes
/// it. Not public API.
#[doc(hidden)]
pub fn column_type_name(column: &ColumnDef, dialect: &dyn Dialect) -> Result<String, RenderError> {
    Ok(types::type_name(column, dialect.id())?)
}

/// The key parts of `index` and its condition, as `CREATE INDEX` writes them
/// on `dialect`. Not public API.
#[doc(hidden)]
pub fn index_key_text(
    index: &Index,
    dialect: &dyn Dialect,
) -> Result<(Vec<IndexKeyText>, Option<String>), RenderError> {
    let mut ddl = Ddl {
        target: dialect,
        dialect: dialect.id(),
        syntax: syntax_for(dialect)?,
        sql: String::new(),
    };
    let mut parts = Vec::with_capacity(index.parts.len());

    for part in &index.parts {
        parts.push(match part {
            IndexPart::Column(column) => IndexKeyText::Column(column.name),
            IndexPart::Expr(part) => match &part.expr.node {
                ExprNode::Column(column) => IndexKeyText::Column(column.name),
                _ => {
                    ddl.expr(index.name, index.table, &part.expr)?;

                    IndexKeyText::Expression(std::mem::take(&mut ddl.sql))
                }
            },
        });
    }

    ddl.predicates(index)?;

    let predicate = ddl.sql.strip_prefix(" WHERE ").map(str::to_owned);

    Ok((parts, predicate))
}
