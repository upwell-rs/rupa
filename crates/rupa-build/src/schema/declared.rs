//! The enums the migrations declare, matched to the columns of a schema:
//! only PostgreSQL keeps them as types, and only of single values.

use std::collections::HashMap;

use rupa_migrate::schema::ColumnType;
use rupa_migrate::{
    DatabaseColumnType, DatabaseSchema, DatabaseTypeKind, DeclaredColumn, DeclaredEnum, Engine,
};

use super::resolve::{label, qualified, type_key};

/// An enum the migrations declare.
#[derive(Debug, Clone)]
pub(super) struct DeclaredType {
    /// `name`, or `schema.name`.
    pub(super) key: String,
    pub(super) name: String,
    pub(super) labels: Vec<String>,
    /// The bit of each label in a set of the enum.
    bits: Vec<u32>,
}

impl DeclaredType {
    /// The bit a set of the enum keeps for `label`, if it has the label.
    pub(super) fn bit(&self, label: &str) -> Option<u32> {
        let at = self.labels.iter().position(|own| own == label)?;

        self.bits.get(at).copied()
    }
}

/// The enums the migrations declare, and which columns of a schema are
/// theirs.
#[derive(Debug, Clone, Default)]
pub(super) struct Declared {
    types: Vec<DeclaredType>,
    /// The type of each column, by `table.column`.
    columns: HashMap<String, usize>,
}

impl Declared {
    /// Matches `enums` to the columns of `schema`, giving each column the
    /// type its enum has on the engine. Returns, besides, a warning for each
    /// column the schema no longer has as the migrations made it.
    pub(super) fn apply(
        enums: Vec<DeclaredEnum>,
        schema: &mut DatabaseSchema,
    ) -> (Self, Vec<String>) {
        let mut declared = Self::default();
        let mut warnings = Vec::new();

        for found in enums {
            let at = declared.types.len();
            let key = qualified(found.schema.as_deref(), &found.name).into_owned();
            let (labels, bits): (Vec<String>, Vec<u32>) = found
                .labels
                .into_iter()
                .map(|label| (label.name, label.bit))
                .unzip();
            let ty = DeclaredType {
                key,
                name: found.name,
                labels,
                bits,
            };

            for column in &found.columns {
                match retype(schema, &ty, column) {
                    Ok(retyped) => {
                        declared.columns.insert(retyped.name, at);
                        warnings.extend(retyped.warning);
                    }
                    Err(warning) => warnings.push(warning),
                }
            }

            declared.types.push(ty);
        }

        (declared, warnings)
    }

    /// The enum of the column `table.column`.
    pub(super) fn of_column(&self, column: &str) -> Option<&DeclaredType> {
        self.columns.get(column).map(|&at| &self.types[at])
    }

    /// The enum of the type `key`.
    pub(super) fn of_type(&self, key: &str) -> Option<&DeclaredType> {
        self.types.iter().find(|ty| ty.key == key)
    }

    pub(super) fn types(&self) -> impl Iterator<Item = &DeclaredType> {
        self.types.iter()
    }
}

/// A column given the type of its enum.
struct Retyped {
    /// How options name it: `table.column`.
    name: String,
    /// What to check about it.
    warning: Option<String>,
}

/// Gives `column` of `schema` the type a column of the enum `ty` has, or says
/// why it can't.
fn retype(
    schema: &mut DatabaseSchema,
    ty: &DeclaredType,
    column: &DeclaredColumn,
) -> Result<Retyped, String> {
    let engine = schema.engine;
    let native = schema.types.iter().find_map(|own| match &own.kind {
        DatabaseTypeKind::Enum(labels) if type_key(own) == ty.key.as_str() => Some(labels),
        _ => None,
    });
    let missing = |table: &str| {
        format!(
            "the column `{table}.{}`, which the migrations give the enum `{}`, is gone, so the \
             enum is not given to it",
            column.column, ty.key
        )
    };
    let table = schema
        .tables
        .iter_mut()
        .find(|table| table.schema == column.schema && table.name == column.table)
        .ok_or_else(|| missing(&column.table))?;
    let table_name = label(table);
    let found = table
        .columns
        .iter_mut()
        .find(|own| own.name == column.column)
        .ok_or_else(|| missing(&table_name))?;
    let name = format!("{table_name}.{}", found.name);
    let labels = || native.map_or_else(|| ty.labels.clone(), Clone::clone);
    let retyped = match (engine, column.set, &found.ty) {
        (
            Engine::Sqlite,
            false,
            DatabaseColumnType::Enum(_)
            | DatabaseColumnType::Named { .. }
            | DatabaseColumnType::Known(ColumnType::VarChar(256) | ColumnType::Text),
        ) => Some(DatabaseColumnType::Enum(labels())),
        (
            Engine::Sqlite,
            true,
            DatabaseColumnType::Set(_)
            | DatabaseColumnType::Known(ColumnType::Int | ColumnType::BigInt),
        ) => Some(DatabaseColumnType::Set(labels())),
        (Engine::Postgres, true, DatabaseColumnType::Set(_)) => {
            Some(DatabaseColumnType::Set(labels()))
        }
        (Engine::Postgres, true, DatabaseColumnType::Unknown) if found.declared == "bit(64)" => {
            Some(DatabaseColumnType::Set(labels()))
        }
        (Engine::MySql, false, DatabaseColumnType::Enum(_))
        | (Engine::MySql, true, DatabaseColumnType::Set(_)) => None,
        (Engine::Postgres, false, DatabaseColumnType::Named { schema, name })
            if qualified(schema.as_deref(), name) == ty.key.as_str() =>
        {
            None
        }
        _ => {
            return Err(format!(
                "the column `{name}` has the type `{}`, not the one the migrations give it with \
                 the enum `{}`, so the enum is not given to it",
                found.declared, ty.key
            ));
        }
    };

    if let Some(retyped) = retyped {
        found.ty = retyped;
    }

    let warning = match &found.ty {
        DatabaseColumnType::Set(labels) if labels.iter().any(|own| ty.bit(own).is_none()) => {
            Some(format!(
                "the set column `{name}` has labels the migrations don't give the enum `{}`, so \
                 its variants get the bits of their positions; check them against the rows",
                ty.key
            ))
        }
        _ => None,
    };

    Ok(Retyped { name, warning })
}
