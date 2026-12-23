//! Giving a column the type of the enum the migrations declare for it, which
//! the database doesn't tell.

use rupa_migrate::schema::ColumnType;
use rupa_migrate::{
    DatabaseColumnType, DatabaseSchema, DatabaseTypeKind, DeclaredColumn, DeclaredForm, Engine,
};

use super::declared::DeclaredType;
use super::resolve::{label, qualified, type_key};
use super::warning::Warning;

/// How two names are compared.
type Same = fn(&str, &str) -> bool;

/// Gives `column` of `schema` the type a column of the enum `ty` has, and
/// returns how options name it, `table.column`, or says why it can't.
pub(super) fn retype(
    schema: &mut DatabaseSchema,
    ty: &DeclaredType,
    column: &DeclaredColumn,
) -> Result<String, Warning> {
    let engine = schema.engine;
    let native = schema.types.iter().find_map(|own| match &own.kind {
        DatabaseTypeKind::Enum(labels) if type_key(own) == ty.key.as_str() => Some(labels),
        _ => None,
    });
    let gone = |table: &str| Warning::Gone {
        column: format!("{table}.{}", column.column),
        enumeration: ty.key.clone(),
    };
    let table = find(engine, &mut schema.tables, |table, same| {
        let schemas = match (&table.schema, &column.schema) {
            (Some(own), Some(other)) => same(own, other),
            (None, None) => true,
            _ => false,
        };

        schemas && same(&table.name, &column.table)
    })
    .ok_or_else(|| gone(&qualified(column.schema.as_deref(), &column.table)))?;
    let table_name = label(table);
    let found = find(engine, &mut table.columns, |own, same| {
        same(&own.name, &column.column)
    })
    .ok_or_else(|| gone(&table_name))?;
    let name = format!("{table_name}.{}", found.name);
    let labels = || native.unwrap_or(&ty.labels).clone();
    let retyped = match (engine, column.form, &found.ty) {
        (
            Engine::Sqlite,
            DeclaredForm::One,
            DatabaseColumnType::Enum(_)
            | DatabaseColumnType::Named { .. }
            | DatabaseColumnType::Known(ColumnType::VarChar(256) | ColumnType::Text),
        ) => Some(DatabaseColumnType::Enum(labels())),
        (
            Engine::Sqlite,
            DeclaredForm::Set,
            DatabaseColumnType::Set(_)
            | DatabaseColumnType::Known(ColumnType::Int | ColumnType::BigInt),
        )
        | (Engine::Postgres, DeclaredForm::Set, DatabaseColumnType::Set(_)) => {
            Some(DatabaseColumnType::Set(labels()))
        }
        (Engine::Postgres, DeclaredForm::Set, DatabaseColumnType::Unknown)
            if found.declared == "bit(64)" =>
        {
            Some(DatabaseColumnType::Set(labels()))
        }
        (Engine::MySql, DeclaredForm::One, DatabaseColumnType::Enum(own))
        | (Engine::MySql, DeclaredForm::Set, DatabaseColumnType::Set(own)) => {
            if *own != ty.labels {
                return Err(Warning::LabelsDiffer {
                    column: name,
                    enumeration: ty.key.clone(),
                });
            }

            None
        }
        (Engine::Postgres, DeclaredForm::One, DatabaseColumnType::Named { schema, name })
            if qualified(schema.as_deref(), name) == ty.key.as_str() =>
        {
            None
        }
        _ => {
            return Err(Warning::OtherType {
                column: name,
                declared: found.declared.clone(),
                enumeration: ty.key.clone(),
            });
        }
    };

    if let Some(retyped) = retyped {
        found.ty = retyped;
    }

    Ok(name)
}

/// The one of `items` that `is` finds by its exact name, or, since only
/// PostgreSQL always tells names of another case apart, the only one it finds
/// without regard to case.
fn find<T>(engine: Engine, items: &mut [T], is: impl Fn(&T, Same) -> bool) -> Option<&mut T> {
    let exact = items.iter().position(|item| is(item, |a, b| a == b));
    let mut near = items
        .iter()
        .enumerate()
        .filter(|(_, item)| engine != Engine::Postgres && is(item, str::eq_ignore_ascii_case))
        .map(|(at, _)| at);
    let at = match (exact, near.next(), near.next()) {
        (Some(exact), ..) => exact,
        (None, Some(only), None) => only,
        _ => return None,
    };

    items.get_mut(at)
}
