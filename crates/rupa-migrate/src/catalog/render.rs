//! What an operation of a plan sends, normalized or rendered for a dialect
//! and checked by its script grammar.

use rupa_core::dialect::{DialectId, DynDialect};
use rupa_core::schema::SchemaOp;
use rupa_sql::ddl::{CurrentTypes, render_schema_with};

use super::ValidationError;
use crate::{Engine, Operation};

/// An operation's script as apply sends it, with the labels an enum was
/// declared with: a planned script normalized and checked by `dialect`'s
/// grammar, or a schema operation rendered for it and checked by the same
/// grammar. A commit has none.
pub(crate) fn render(operation: &Operation, dialect: DialectId) -> Result<String, ValidationError> {
    match operation {
        Operation::Sql(sql) => {
            let sql = normalize(sql, "planned SQL")?;

            crate::validate_script(&sql, dialect)?;

            Ok(sql)
        }
        Operation::Schema(op) => render_step(op, dialect, &|_| None),
        Operation::Native { engine, sql } => {
            native(*engine, dialect)?;

            let sql = normalize(sql, "native SQL")?;

            crate::validate_script(&sql, dialect)?;

            Ok(sql)
        }
        Operation::Commit => Ok(String::new()),
    }
}

/// The schema step `op` on `dialect`, once the types are `current`. Rendered
/// SQL has no BOM or carriage returns, so it is validated as rendered.
pub(crate) fn render_step(
    op: &SchemaOp,
    dialect: DialectId,
    current: CurrentTypes<'_>,
) -> Result<String, ValidationError> {
    let sql = render_schema_with(op, &DynDialect::new(dialect), &|ty| current(ty))?;

    crate::validate_script(&sql, dialect)?;

    Ok(sql)
}

/// Refuses a native operation of `engine` on a `dialect` session.
pub(crate) fn native(engine: Engine, dialect: DialectId) -> Result<(), ValidationError> {
    if engine.dialect() != dialect {
        return Err(ValidationError::Native { engine, dialect });
    }

    Ok(())
}

/// `source` without a BOM and with `\n` line ends, refusing a lone carriage
/// return in what `path` names.
pub(crate) fn normalize(source: &str, path: &str) -> Result<String, ValidationError> {
    let normalized = source
        .strip_prefix('\u{feff}')
        .unwrap_or(source)
        .replace("\r\n", "\n");

    if normalized.contains('\r') {
        return Err(ValidationError::Source(path.into()));
    }

    Ok(normalized)
}
