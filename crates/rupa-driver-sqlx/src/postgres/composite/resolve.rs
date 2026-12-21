//! The fields of composite types, read from the catalog and checked once
//! per connection.

use rupa_core::custom::{CustomType, FieldMismatch, TypeName};
use rupa_core::{SqlType, Value};
use sqlx::postgres::PgConnection;

use crate::composites::{Composites, Field, FieldKind};

/// The fields of the composite type `$1` names, in their order: the name,
/// the type, and the type it stores and that type's kind, a domain being
/// over its base type. No rows when there is no such composite type.
const FIELDS: &str = "SELECT a.attname::pg_catalog.text, \
    a.atttypid::pg_catalog.int8, b.oid::pg_catalog.int8, b.typtype::pg_catalog.text \
    FROM pg_catalog.pg_attribute a \
    JOIN pg_catalog.pg_type t ON a.attrelid OPERATOR(pg_catalog.=) t.typrelid \
    JOIN pg_catalog.pg_type f ON f.oid OPERATOR(pg_catalog.=) a.atttypid \
    JOIN pg_catalog.pg_type b ON b.oid OPERATOR(pg_catalog.=) CASE \
        WHEN f.typtype OPERATOR(pg_catalog.=) 'd' THEN f.typbasetype ELSE f.oid END \
    WHERE t.oid OPERATOR(pg_catalog.=) pg_catalog.to_regtype($1) \
    AND t.typtype OPERATOR(pg_catalog.=) 'c' \
    AND a.attnum OPERATOR(pg_catalog.>) 0 AND NOT a.attisdropped \
    ORDER BY a.attnum";

/// A row of [`FIELDS`].
type FieldRow = (String, i64, i64, String);

/// Checks the composite types of `values`, and those of their fields, each
/// once per connection. A type the database lacks is left for the
/// statement to fail on.
pub(in crate::postgres) async fn resolve(
    conn: &mut PgConnection,
    composites: &Composites,
    values: &[Value],
) -> Result<(), sqlx::Error> {
    let mut pending: Vec<&'static CustomType> = values
        .iter()
        .filter_map(|value| match value {
            Value::Composite(composite) => Some(composite.ty()),
            _ => None,
        })
        .collect();

    while let Some(ty) = pending.pop() {
        if composites.get(ty).is_some() {
            continue;
        }

        let rows: Vec<FieldRow> = sqlx::query_as(FIELDS)
            .bind(name(ty).quoted())
            .fetch_all(&mut *conn)
            .await?;

        if rows.is_empty() {
            continue;
        }

        FieldMismatch::check(ty, rows.iter().map(|row| row.0.as_str()))
            .map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        composites.insert(*ty, rows.iter().map(field).collect::<Result<_, _>>()?);
        pending.extend(ty.fields().iter().filter_map(|field| match field.sql_type {
            SqlType::Custom(nested) if nested.is_composite() => Some(nested),
            _ => None,
        }));
    }

    Ok(())
}

/// The PostgreSQL type of `ty`, which a composite always names.
pub(super) fn name(ty: &CustomType) -> TypeName {
    ty.name
        .expect("a composite type always has a PostgreSQL name")
}

/// A field as [`FIELDS`] gives it.
fn field((_, oid, base, kind): &FieldRow) -> Result<Field, sqlx::Error> {
    let to_oid = |n: i64| u32::try_from(n).map_err(|e| sqlx::Error::Decode(Box::new(e)));

    Ok(Field {
        oid: to_oid(*oid)?,
        base: to_oid(*base)?,
        kind: match kind.as_str() {
            "e" => FieldKind::Enum,
            "c" => FieldKind::Composite,
            _ => FieldKind::Other,
        },
    })
}
