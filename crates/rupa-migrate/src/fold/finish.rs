//! The schema so far as the engine's catalog reports it.

use super::Context;
use super::parts::{KeyKind, TableState, TypeBody, TypeState};
use crate::database::separate_uniques;
use crate::{
    DatabaseSchema, DatabaseTable, DatabaseType, DatabaseTypeKind, DatabaseUnique, Engine, Supplied,
};

impl<M> Context<M> {
    /// The schema as `read_schema` reports it: tables and types in
    /// order of schema and name, and types on PostgreSQL alone.
    pub(crate) fn finish(self) -> DatabaseSchema {
        let engine = self.engine;
        let mut schema = DatabaseSchema::new(engine);

        if engine == Engine::Postgres {
            schema.types = self.types.into_iter().map(database_type).collect();
        }

        schema.tables = self
            .tables
            .into_iter()
            .map(|table| database_table(engine, table))
            .collect();
        schema
            .types
            .sort_by(|a, b| (&a.schema, &a.name).cmp(&(&b.schema, &b.name)));
        schema
            .tables
            .sort_by(|a, b| (&a.schema, &a.name).cmp(&(&b.schema, &b.name)));

        if engine == Engine::MySql {
            separate_uniques(&mut schema.tables);
        }

        schema
    }
}

fn database_type<M>(ty: TypeState<M>) -> DatabaseType {
    let kind = match ty.body {
        TypeBody::Enum(labels) => {
            DatabaseTypeKind::Enum(labels.into_iter().map(|l| l.name).collect())
        }
        TypeBody::Composite(fields) => {
            DatabaseTypeKind::Composite(fields.into_iter().map(|f| f.column).collect())
        }
    };

    DatabaseType {
        schema: ty.ty.schema,
        ..DatabaseType::new(ty.ty.name, kind)
    }
}

/// A table as `engine` reports it. SQLite names neither unique nor foreign
/// keys, and makes a lone `INTEGER` key column the rowid, which it assigns.
fn database_table<M>(engine: Engine, table: TableState<M>) -> DatabaseTable {
    let named = engine != Engine::Sqlite;
    let primary_key = table.primary_key().to_vec();
    let rowid = match primary_key.as_slice() {
        [key] if engine == Engine::Sqlite => Some(key.as_str()),
        _ => None,
    };
    let mut columns: Vec<_> = table.columns.into_iter().map(|c| c.column).collect();
    let uniques = table
        .constraints
        .into_iter()
        .filter(|constraint| constraint.kind == KeyKind::Unique)
        .map(|constraint| DatabaseUnique {
            name: constraint.name.filter(|_| named),
            ..DatabaseUnique::new(constraint.columns)
        })
        .collect();

    for column in &mut columns {
        let alias = rowid.is_some_and(|key| {
            key.eq_ignore_ascii_case(&column.name)
                && column.declared.eq_ignore_ascii_case("INTEGER")
        });

        if alias {
            column.supplied = Some(Supplied::Identity);
        } else if engine == Engine::Sqlite && column.supplied == Some(Supplied::Identity) {
            column.supplied = None;
        }
    }

    DatabaseTable {
        schema: table.schema,
        columns,
        primary_key,
        foreign_keys: table.foreign_keys,
        uniques,
        indexes: table.indexes.into_iter().map(|index| index.index).collect(),
        comment: table.comment,
        ..DatabaseTable::new(table.name)
    }
}
