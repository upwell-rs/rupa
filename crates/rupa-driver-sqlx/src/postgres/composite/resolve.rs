//! The fields of composite types, read from the catalog and checked once
//! per connection, and the oids of the named types array elements are of.

use rupa_core::custom::{CustomType, FieldMismatch};
use rupa_core::{SqlType, Value};
use sqlx::postgres::PgConnection;

use crate::SqlxError;
use crate::composites::{Composites, Field, FieldKind};

/// The composite type `$1` names, or else the one of the oid `$2`, with its
/// fields in their order: the type's oid, then each field's name, type, and
/// the type it stores and that type's kind, a domain being over its base
/// type. One row without a field for a type of none, and no rows when there
/// is no such composite type.
const FIELDS: &str = "SELECT t.oid::pg_catalog.int8, a.attname::pg_catalog.text, \
    a.atttypid::pg_catalog.int8, b.oid::pg_catalog.int8, b.typtype::pg_catalog.text \
    FROM pg_catalog.pg_type t \
    LEFT JOIN pg_catalog.pg_attribute a ON a.attrelid OPERATOR(pg_catalog.=) t.typrelid \
        AND a.attnum OPERATOR(pg_catalog.>) 0 AND NOT a.attisdropped \
    LEFT JOIN pg_catalog.pg_type f ON f.oid OPERATOR(pg_catalog.=) a.atttypid \
    LEFT JOIN pg_catalog.pg_type b ON b.oid OPERATOR(pg_catalog.=) CASE \
        WHEN f.typtype OPERATOR(pg_catalog.=) 'd' THEN f.typbasetype ELSE f.oid END \
    WHERE t.oid OPERATOR(pg_catalog.=) COALESCE( \
        pg_catalog.to_regtype($1)::pg_catalog.oid, $2::pg_catalog.oid) \
    AND t.typtype OPERATOR(pg_catalog.=) 'c' \
    ORDER BY a.attnum";

/// The oid of the type `$1` names, `NULL` when there is none.
const OID: &str = "SELECT pg_catalog.to_regtype($1)::pg_catalog.oid::pg_catalog.int8";

/// A row of [`FIELDS`].
type FieldRow = (
    i64,
    Option<String>,
    Option<i64>,
    Option<i64>,
    Option<String>,
);

/// A composite type to check, and the type of the field of another
/// composite it is the value of, if it is one.
type Pending = (&'static CustomType, Option<u32>);

/// Checks the composite types of `values`, those of their fields and those
/// arrays hold, each once per connection, and finds the enum types arrays
/// hold, an array that is a composite's field too. A nested composite is
/// checked against the type its field has in the database, not the one its
/// Rust type names; one an array holds, against the one its Rust type
/// names. A type the database lacks is left for the statement to fail on.
pub(in crate::postgres) async fn resolve(
    conn: &mut PgConnection,
    composites: &mut Composites,
    values: &[Value],
) -> Result<(), SqlxError> {
    let mut pending: Vec<Pending> = Vec::new();

    for value in values {
        match value {
            Value::Composite(composite) => pending.push((composite.ty(), None)),
            Value::Array(array) => element(conn, composites, &mut pending, array.ty()).await?,
            _ => {}
        }
    }

    while let Some((ty, field_of)) = pending.pop() {
        let oid = match field_of.or_else(|| composites.oid(ty)) {
            Some(oid) if composites.fields(ty, oid).is_some() => oid,
            oid => match check(conn, composites, ty, oid).await? {
                Some(oid) => oid,
                None => continue,
            },
        };
        let Some(fields) = composites.fields(ty, oid) else {
            continue;
        };

        pending.extend(nested(ty, fields));

        for field in ty.fields() {
            if let SqlType::Custom(array) = field.sql_type {
                element(conn, composites, &mut pending, array).await?;
            }
        }
    }

    Ok(())
}

/// Readies the named type the array type `ty` holds, if it is one: a
/// composite to check, or an enum to find now. Any other type is left.
async fn element(
    conn: &mut PgConnection,
    composites: &mut Composites,
    pending: &mut Vec<Pending>,
    ty: &'static CustomType,
) -> Result<(), SqlxError> {
    let Some(SqlType::Custom(element)) = ty.element() else {
        return Ok(());
    };

    if element.name.is_none() {
        return Ok(());
    }

    if element.is_composite() {
        pending.push((element, None));
    } else if composites.oid(element).is_none() {
        find(conn, composites, element).await?;
    }

    Ok(())
}

/// Finds the type `ty` names, an enum's, and records its oid.
async fn find(
    conn: &mut PgConnection,
    composites: &mut Composites,
    ty: &'static CustomType,
) -> Result<(), SqlxError> {
    let Some(name) = ty.name else {
        return Ok(());
    };
    let oid: Option<i64> = sqlx::query_scalar(OID)
        .bind(name.quoted())
        .fetch_one(&mut *conn)
        .await?;

    if let Some(oid) = oid {
        composites.name(*ty, to_oid(oid)?);
    }

    Ok(())
}

/// Reads the composite type of `oid`, or else the one `ty` names, from the
/// catalog, checks its fields against `ty`'s and records them, and, found by
/// name, records its oid as `ty`'s. Its oid, or `None` when there is no such
/// composite type.
async fn check(
    conn: &mut PgConnection,
    composites: &mut Composites,
    ty: &'static CustomType,
    oid: Option<u32>,
) -> Result<Option<u32>, SqlxError> {
    let rows: Vec<FieldRow> = sqlx::query_as(FIELDS)
        .bind(oid.is_none().then(|| ty.composite_name().quoted()))
        .bind(oid.map(i64::from))
        .fetch_all(&mut *conn)
        .await?;
    let Some((found, ..)) = rows.first() else {
        return Ok(None);
    };
    let found = to_oid(*found)?;
    let fields = rows
        .iter()
        .filter_map(field)
        .collect::<Result<Vec<_>, _>>()?;

    FieldMismatch::check(ty, fields.iter().map(|(name, _)| *name))
        .map_err(|mismatch| SqlxError::Fields(Box::new(mismatch)))?;
    composites.insert(
        *ty,
        found,
        fields.into_iter().map(|(_, field)| field).collect(),
    );

    if oid.is_none() {
        composites.name(*ty, found);
    }

    Ok(Some(found))
}

/// The composite fields among `ty`'s, each with the type it has in the
/// database. A field whose type is no composite is left for the write to
/// refuse.
fn nested(ty: &'static CustomType, fields: &[Field]) -> impl Iterator<Item = Pending> {
    ty.fields()
        .iter()
        .zip(fields)
        .filter_map(|(declared, field)| match declared.sql_type {
            SqlType::Custom(nested)
                if nested.is_composite() && field.kind == FieldKind::Composite =>
            {
                Some((nested, Some(field.base)))
            }
            _ => None,
        })
}

/// The name and the field a row of [`FIELDS`] gives, if it has a field.
fn field(row: &FieldRow) -> Option<Result<(&str, Field), SqlxError>> {
    let (_, Some(name), Some(oid), Some(base), Some(kind)) = row else {
        return None;
    };

    Some(field_of(*oid, *base, kind).map(|field| (name.as_str(), field)))
}

/// The field of the type `oid`, which stores `base`, of the kind `kind`.
fn field_of(oid: i64, base: i64, kind: &str) -> Result<Field, SqlxError> {
    Ok(Field {
        oid: to_oid(oid)?,
        base: to_oid(base)?,
        kind: match kind {
            "e" => FieldKind::Enum,
            "c" => FieldKind::Composite,
            _ => FieldKind::Other,
        },
    })
}

/// An oid the catalog gives as a `bigint`.
fn to_oid(n: i64) -> Result<u32, SqlxError> {
    u32::try_from(n).map_err(|e| sqlx::Error::Decode(Box::new(e)).into())
}
