//! Builds a schema from the rows of an engine's catalog.

use super::rows::{ColumnRow, IndexRow, KeyRow, LabelRow, TableRow, TypeRow};
use super::types::column_type;
use super::{ReadError, Rows, mysql, sqlite};
use crate::{
    DatabaseColumn, DatabaseColumnType, DatabaseForeignKey, DatabaseIndex, DatabaseIndexPart,
    DatabaseReferentialAction, DatabaseSchema, DatabaseTable, DatabaseType, DatabaseTypeKind,
    DatabaseUnique, Engine, Supplied,
};

#[cfg(test)]
mod tests;

/// What tables and types are ordered and found by: schema and name.
type Key<'a> = (Option<&'a str>, &'a str);

/// The schema `rows` describe on `engine`.
pub(crate) fn assemble<E: std::error::Error>(
    engine: Engine,
    mut rows: Rows,
) -> Result<DatabaseSchema, ReadError<E>> {
    let mut schema = DatabaseSchema::new(engine);

    if engine == Engine::MySql && rows.namespace.iter().all(|row| row.name.is_none()) {
        return Err(ReadError::NoDatabase);
    }

    if engine == Engine::Sqlite {
        sqlite::complete_indexes(&mut rows.indexes)?;
    }

    schema.types = rows
        .types
        .into_iter()
        .map(declared_type)
        .collect::<Result<_, _>>()?;
    schema.types.sort_by(|a, b| type_key(a).cmp(&type_key(b)));
    schema.tables = rows.tables.into_iter().map(table).collect();
    schema
        .tables
        .sort_by(|a, b| table_key(a).cmp(&table_key(b)));

    for row in rows.labels {
        label(&mut schema.types, row)?;
    }

    let (attributes, columns): (Vec<_>, Vec<_>) =
        rows.columns.into_iter().partition(|row| row.of_type != 0);

    for row in attributes {
        attribute(&mut schema, row)?;
    }

    for row in columns {
        column(&mut schema, row)?;
    }

    for row in rows.keys {
        constraint(&mut schema.tables, row)?;
    }

    for row in rows.indexes {
        index(&mut schema.tables, row)?;
    }

    match engine {
        Engine::Postgres => {}
        Engine::MySql => mysql::separate_uniques(&mut schema.tables),
        Engine::Sqlite => sqlite::resolve_references(&mut schema.tables),
    }

    Ok(schema)
}

fn table_key(table: &DatabaseTable) -> Key<'_> {
    (table.schema.as_deref(), &table.name)
}

fn type_key(ty: &DatabaseType) -> Key<'_> {
    (ty.schema.as_deref(), &ty.name)
}

/// The position of the item `wanted` names in `items`, which are sorted by
/// `key`.
fn find<T>(items: &[T], key: fn(&T) -> Key<'_>, wanted: Key<'_>) -> Option<usize> {
    items.binary_search_by(|item| key(item).cmp(&wanted)).ok()
}

/// The table a row belongs to.
fn owner<'t, E: std::error::Error>(
    tables: &'t mut [DatabaseTable],
    schema: Option<&str>,
    name: &str,
) -> Result<&'t mut DatabaseTable, ReadError<E>> {
    match find(tables, table_key, (schema, name)) {
        Some(at) => Ok(&mut tables[at]),
        None => Err(ReadError::Changed(name.to_owned())),
    }
}

/// The kind of the declared type a row belongs to.
fn owner_kind<'t, E: std::error::Error>(
    types: &'t mut [DatabaseType],
    schema: Option<&str>,
    name: &str,
) -> Result<&'t mut DatabaseTypeKind, ReadError<E>> {
    match find(types, type_key, (schema, name)) {
        Some(at) => Ok(&mut types[at].kind),
        None => Err(ReadError::Changed(name.to_owned())),
    }
}

fn unexpected<E: std::error::Error>(object: String, found: String) -> ReadError<E> {
    ReadError::Unexpected { object, found }
}

fn table(row: TableRow) -> DatabaseTable {
    DatabaseTable {
        schema: row.schema,
        comment: row.comment,
        ..DatabaseTable::new(row.name)
    }
}

/// A declared type, still without its labels, attributes or base.
fn declared_type<E: std::error::Error>(row: TypeRow) -> Result<DatabaseType, ReadError<E>> {
    let kind = match row.kind.as_str() {
        "enum" => DatabaseTypeKind::Enum(Vec::new()),
        "composite" => DatabaseTypeKind::Composite(Vec::new()),
        "domain" => DatabaseTypeKind::Domain(Box::new(DatabaseColumn::new(
            "",
            "",
            DatabaseColumnType::Unknown,
        ))),
        _ => return Err(unexpected(row.name, row.kind)),
    };

    Ok(DatabaseType {
        schema: row.schema,
        comment: row.comment,
        ..DatabaseType::new(row.name, kind)
    })
}

fn label<E: std::error::Error>(
    types: &mut [DatabaseType],
    row: LabelRow,
) -> Result<(), ReadError<E>> {
    match owner_kind(types, row.schema.as_deref(), &row.owner)? {
        DatabaseTypeKind::Enum(labels) => labels.push(row.label),
        _ => return Err(ReadError::Changed(row.owner)),
    }

    Ok(())
}

/// Adds an attribute to its composite type, or its base to a domain.
fn attribute<E: std::error::Error>(
    schema: &mut DatabaseSchema,
    mut row: ColumnRow,
) -> Result<(), ReadError<E>> {
    let supplied = supplied(&row)?;
    let ty = described_type(schema.engine, &mut row);

    match owner_kind(&mut schema.types, row.schema.as_deref(), &row.owner)? {
        DatabaseTypeKind::Composite(attributes) => attributes.push(finish(row, ty, supplied)),
        DatabaseTypeKind::Domain(base) => **base = finish(row, ty, supplied),
        DatabaseTypeKind::Enum(_) => return Err(ReadError::Changed(row.owner)),
    }

    Ok(())
}

/// Adds a column to its table. A domain's `NOT NULL` holds for the column
/// too, and so does its default unless the column has its own, `NULL`
/// included.
fn column<E: std::error::Error>(
    schema: &mut DatabaseSchema,
    mut row: ColumnRow,
) -> Result<(), ReadError<E>> {
    let mut supplied = supplied(&row)?;
    let ty = described_type(schema.engine, &mut row);
    let mut domain = domain(&schema.types, &ty);

    if let (Some(base), None) = (domain, &row.supplied) {
        supplied = base.supplied;
    }

    while let Some(base) = domain {
        row.nullable &= i64::from(base.nullable);
        domain = self::domain(&schema.types, &base.ty);
    }

    owner(&mut schema.tables, row.schema.as_deref(), &row.owner)?
        .columns
        .push(finish(row, ty, supplied));

    Ok(())
}

/// The base of `ty`, if it is a domain.
fn domain<'t>(types: &'t [DatabaseType], ty: &DatabaseColumnType) -> Option<&'t DatabaseColumn> {
    let DatabaseColumnType::Named { schema, name } = ty else {
        return None;
    };

    match &types[find(types, type_key, (schema.as_deref(), name))?].kind {
        DatabaseTypeKind::Domain(base) => Some(base),
        _ => None,
    }
}

/// The type a column row describes, whose name is moved out of it.
fn described_type(engine: Engine, row: &mut ColumnRow) -> DatabaseColumnType {
    let Some(name) = row.type_name.take() else {
        return if row.builtin != 0 {
            column_type(engine, &row.declared)
        } else {
            DatabaseColumnType::Unknown
        };
    };
    let named = DatabaseColumnType::Named {
        schema: row.type_schema.take(),
        name,
    };

    if row.array != 0 {
        DatabaseColumnType::Array(Box::new(named))
    } else {
        named
    }
}

/// How the database supplies the column's value; an explicit `DEFAULT NULL`
/// supplies none.
fn supplied<E: std::error::Error>(row: &ColumnRow) -> Result<Option<Supplied>, ReadError<E>> {
    match row.supplied.as_deref() {
        None | Some("null") => Ok(None),
        Some("identity") => Ok(Some(Supplied::Identity)),
        Some("computed") => Ok(Some(Supplied::Computed)),
        Some("default") => Ok(Some(Supplied::Default)),
        Some(other) => Err(unexpected(row.name.clone(), other.to_owned())),
    }
}

fn finish(row: ColumnRow, ty: DatabaseColumnType, supplied: Option<Supplied>) -> DatabaseColumn {
    DatabaseColumn {
        nullable: row.nullable != 0,
        supplied,
        comment: row.comment,
        ..DatabaseColumn::new(row.name, row.declared, ty)
    }
}

/// Adds one column of a key to its table; position 1 starts a new key.
fn constraint<E: std::error::Error>(
    tables: &mut [DatabaseTable],
    row: KeyRow,
) -> Result<(), ReadError<E>> {
    let starts = row.position == 1;
    let table = owner(tables, row.schema.as_deref(), &row.owner)?;

    match row.kind.as_str() {
        "primary" => table.primary_key.push(row.column),
        "unique" if starts => table.uniques.push(DatabaseUnique {
            name: row.name,
            ..DatabaseUnique::new(vec![row.column])
        }),
        "unique" => match table.uniques.last_mut() {
            Some(unique) => unique.columns.push(row.column),
            None => return Err(ReadError::Changed(row.owner)),
        },
        "foreign" if starts => {
            let foreign_key = foreign_key(row)?;

            table.foreign_keys.push(foreign_key);
        }
        "foreign" => match table.foreign_keys.last_mut() {
            Some(foreign_key) => {
                foreign_key.columns.push(row.column);
                foreign_key.references.extend(row.referenced_column);
            }
            None => return Err(ReadError::Changed(row.owner)),
        },
        _ => return Err(unexpected(row.owner, row.kind)),
    }

    Ok(())
}

/// A foreign key with its first column.
fn foreign_key<E: std::error::Error>(row: KeyRow) -> Result<DatabaseForeignKey, ReadError<E>> {
    let on_update = action(&row.owner, row.on_update)?;
    let on_delete = action(&row.owner, row.on_delete)?;
    let Some(referenced) = row.referenced_table else {
        return Err(ReadError::Changed(row.owner));
    };

    Ok(DatabaseForeignKey {
        name: row.name,
        schema: row.referenced_schema,
        on_delete,
        on_update,
        ..DatabaseForeignKey::new(
            vec![row.column],
            referenced,
            row.referenced_column.into_iter().collect(),
        )
    })
}

/// The referential action SQL spells `name`, on a key of `table`.
fn action<E: std::error::Error>(
    table: &str,
    name: Option<String>,
) -> Result<DatabaseReferentialAction, ReadError<E>> {
    match name.as_deref() {
        Some("NO ACTION") => Ok(DatabaseReferentialAction::NoAction),
        Some("RESTRICT") => Ok(DatabaseReferentialAction::Restrict),
        Some("CASCADE") => Ok(DatabaseReferentialAction::Cascade),
        Some("SET NULL") => Ok(DatabaseReferentialAction::SetNull),
        Some("SET DEFAULT") => Ok(DatabaseReferentialAction::SetDefault),
        _ => Err(unexpected(table.to_owned(), name.unwrap_or_default())),
    }
}

/// Adds one part of an index to its table; position 1 starts a new index.
fn index<E: std::error::Error>(
    tables: &mut [DatabaseTable],
    row: IndexRow,
) -> Result<(), ReadError<E>> {
    let table = owner(tables, row.schema.as_deref(), &row.owner)?;
    let part = match (row.column, row.prefix, row.expression) {
        (Some(column), None, _) => DatabaseIndexPart::Column(column),
        (Some(column), Some(length), _) => match u32::try_from(length) {
            Ok(length) => DatabaseIndexPart::Prefix { column, length },
            Err(_) => return Err(unexpected(row.name, length.to_string())),
        },
        (None, _, Some(expression)) => DatabaseIndexPart::Expression(expression),
        (None, _, None) => return Err(ReadError::Changed(row.name)),
    };

    if row.position == 1 {
        table.indexes.push(DatabaseIndex {
            unique: row.unique != 0,
            predicate: row.predicate,
            ..DatabaseIndex::new(row.name, vec![part])
        });

        return Ok(());
    }

    match table.indexes.last_mut() {
        Some(index) => index.parts.push(part),
        None => return Err(ReadError::Changed(row.name)),
    }

    Ok(())
}
