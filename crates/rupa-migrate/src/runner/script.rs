//! The preparation of the scripts and schema operations a migration runs.

use rupa_core::dialect::DialectId;

use crate::Error;

/// A script prepared for the session: normalized and lexically validated.
pub(crate) fn prepare_script<E: std::error::Error>(
    sql: &str,
    dialect: DialectId,
) -> Result<String, Error<E>> {
    let normalized = crate::catalog::normalize(sql, "script")?;

    crate::validate_script(&normalized, dialect).map_err(|e| Error::Validation(e.into()))?;

    Ok(normalized)
}

/// A schema operation rendered for `dialect` and checked by its script
/// grammar as [`prepare_script`] checks a user script. Rendered SQL has no
/// BOM or carriage returns, so it is validated as rendered, not normalized.
pub(crate) fn prepare_schema<E: std::error::Error>(
    op: &rupa_core::schema::SchemaOp,
    dialect: &dyn rupa_core::dialect::Dialect,
) -> Result<String, Error<E>> {
    let sql = rupa_sql::render_schema(op, dialect).map_err(|e| Error::Validation(e.into()))?;

    crate::validate_script(&sql, dialect.id()).map_err(|e| Error::Validation(e.into()))?;

    Ok(sql)
}
