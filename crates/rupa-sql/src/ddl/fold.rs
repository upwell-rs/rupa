//! How a dialect writes a column's type and an index's key, for folding
//! plans into the schema a database would report. Not public API.

use rupa_core::Dialect;
use rupa_core::ir::TableRef;
use rupa_core::schema::{ColumnDef, DdlExpr, Index, IndexPart};

use super::custom::CurrentLabels;
use super::render::Ddl;
use super::types;
use crate::writer::ColumnNames;
use crate::{RenderError, syntax_for};

/// An index's key and condition as a dialect writes them. Not public API.
#[doc(hidden)]
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexKeyText {
    /// The parts of the key, in order.
    pub parts: Vec<IndexKeyPart>,
    /// The condition of a partial index, as rupa writes it.
    pub predicate: Option<String>,
    /// Every column a part or the condition names, under the name the index
    /// has for it.
    pub columns: Vec<&'static str>,
}

/// One part of an index key as a dialect writes it. Not public API.
#[doc(hidden)]
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexKeyPart {
    /// The column's name, or the expression as rupa writes it.
    pub text: String,
    /// What the text is.
    pub kind: IndexKeyPartKind,
}

/// What one part of an index key is. Not public API.
#[doc(hidden)]
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexKeyPartKind {
    /// A column.
    Column,
    /// An expression.
    Expression,
}

/// The type `column` is declared with on `dialect`, as `CREATE TABLE` writes
/// it once the enums have `labels`. Not public API.
#[doc(hidden)]
pub fn column_type_name(
    column: &ColumnDef,
    dialect: &dyn Dialect,
    labels: CurrentLabels<'_>,
) -> Result<String, RenderError> {
    Ok(types::type_name(column, dialect.id(), labels)?)
}

/// The key of `index` and its condition, as `CREATE INDEX` writes them on
/// `dialect` once its columns were `renamed`, each given with its name now.
/// Not public API.
#[doc(hidden)]
pub fn index_key_text(
    index: &Index,
    renamed: &[(&'static str, String)],
    dialect: &dyn Dialect,
) -> Result<IndexKeyText, RenderError> {
    let names = ColumnNames {
        renamed,
        ..ColumnNames::default()
    };
    let mut ddl = ddl(&names, dialect)?;
    let mut parts = Vec::with_capacity(index.parts.len());

    for part in &index.parts {
        let part = match part {
            IndexPart::Column(column) => {
                names.written.borrow_mut().push(column.name);

                IndexKeyPart {
                    text: names.current(column.name).to_owned(),
                    kind: IndexKeyPartKind::Column,
                }
            }
            IndexPart::Expr(part) => {
                ddl.expr(index.name, index.table, &part.expr)?;

                let text = std::mem::take(&mut ddl.sql);
                let column = names.written.borrow().last().copied();

                match column {
                    Some(column) if ddl.bare_column(&part.expr.node, 0) => IndexKeyPart {
                        text: names.current(column).to_owned(),
                        kind: IndexKeyPartKind::Column,
                    },
                    _ => IndexKeyPart {
                        text,
                        kind: IndexKeyPartKind::Expression,
                    },
                }
            }
        };

        parts.push(part);
    }

    ddl.predicates(index)?;

    let predicate = ddl.sql.strip_prefix(" WHERE ").map(str::to_owned);

    Ok(IndexKeyText {
        parts,
        predicate,
        columns: written(names),
    })
}

/// The expression `expr` as `dialect` writes it for `object` of `table`, and
/// the columns it names. Not public API.
#[doc(hidden)]
pub fn expression_text(
    object: &'static str,
    table: TableRef,
    expr: &DdlExpr,
    dialect: &dyn Dialect,
) -> Result<(String, Vec<&'static str>), RenderError> {
    let names = ColumnNames::default();
    let mut ddl = ddl(&names, dialect)?;

    ddl.expr(object, table, expr)?;

    let text = ddl.sql;

    Ok((text, written(names)))
}

/// A script writer that writes columns as `names` has them.
fn ddl<'a>(names: &'a ColumnNames<'a>, dialect: &'a dyn Dialect) -> Result<Ddl<'a>, RenderError> {
    Ok(Ddl {
        target: dialect,
        dialect: dialect.id(),
        syntax: syntax_for(dialect)?,
        sql: String::new(),
        names: Some(names),
        labels: &|_| None,
    })
}

/// The columns written with `names`, each once.
fn written(names: ColumnNames<'_>) -> Vec<&'static str> {
    let mut columns = names.written.into_inner();

    columns.sort_unstable();
    columns.dedup();

    columns
}
