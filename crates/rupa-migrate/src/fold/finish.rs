//! The schema so far as the engine's catalog reports it.

use std::iter;

use super::Context;
use super::names::Qualified;
use super::parts::{ColumnState, KeyKind, Origin, TableState, TypeBody, TypeState, Value};
use crate::database::{separate_uniques, sqlite};
use crate::{
    DatabaseColumn, DatabaseSchema, DatabaseTable, DatabaseType, DatabaseTypeKind, DatabaseUnique,
    Engine, Supplied,
};

impl<M> Context<M> {
    /// The schema as `read_schema` reports it: tables and types in
    /// order of schema and name, and types on PostgreSQL alone.
    pub(crate) fn finish(self) -> DatabaseSchema {
        let engine = self.engine;
        let domains = Domains::of(&self.types);
        let mut schema = DatabaseSchema::new(engine);

        schema.objects = self.reader.objects();

        if engine == Engine::Postgres {
            schema.types = self
                .types
                .into_iter()
                .filter_map(|ty| database_type(ty, &domains))
                .collect();
        }

        schema.tables = self
            .tables
            .into_iter()
            .map(|table| database_table(engine, table, &domains))
            .collect();
        schema
            .types
            .sort_by(|a, b| (&a.schema, &a.name).cmp(&(&b.schema, &b.name)));
        schema
            .tables
            .sort_by(|a, b| (&a.schema, &a.name).cmp(&(&b.schema, &b.name)));

        match engine {
            Engine::Postgres => {}
            Engine::MySql => separate_uniques(&mut schema.tables),
            Engine::Sqlite => sqlite::resolve_references(&mut schema.tables),
        }

        schema
    }
}

/// What each domain adds to the columns of it.
struct Domains(Vec<(Qualified, Domain)>);

/// What a domain adds to a column of it.
#[derive(Debug, Clone, Copy)]
struct Domain {
    /// It or a domain under it refuses `NULL`.
    required: bool,
    /// Its default, which a column without one of its own takes.
    supplied: Option<Supplied>,
}

impl Domains {
    fn of<M>(types: &[TypeState<M>]) -> Self {
        let base = |ty: &Qualified| {
            types.iter().find_map(|own| match &own.body {
                TypeBody::Domain(base) if own.ty == *ty => Some(base),
                _ => None,
            })
        };
        let under = |state: &ColumnState<M>| state.own_type().and_then(|used| base(&used.ty));

        Self(
            types
                .iter()
                .filter_map(|ty| Some((ty, base(&ty.ty)?)))
                .map(|(ty, own)| {
                    let required = iter::successors(Some(own), |state| under(state))
                        .take(types.len())
                        .any(|state| !state.column.nullable);
                    let domain = Domain {
                        required,
                        supplied: own.column.supplied,
                    };

                    (ty.ty.clone(), domain)
                })
                .collect(),
        )
    }

    /// The domain `state` is of, if it is of one.
    fn under<M>(&self, state: &ColumnState<M>) -> Option<Domain> {
        let used = state.own_type()?;

        self.0
            .iter()
            .find(|(ty, _)| *ty == used.ty)
            .map(|(_, domain)| *domain)
    }

    /// The column `state` of a table as a database reports it.
    fn column<M>(&self, state: ColumnState<M>) -> DatabaseColumn {
        let domain = self.under(&state);
        let default = domain
            .and_then(|domain| domain.supplied)
            .filter(|_| state.value != Value::Null);
        let mut column = self.field(state);

        column.supplied = column.supplied.or(default);

        column
    }

    /// The field `state` of a composite type, which takes no default.
    fn field<M>(&self, state: ColumnState<M>) -> DatabaseColumn {
        let required = self.under(&state).is_some_and(|domain| domain.required);
        let mut column = state.column;

        column.nullable &= !required;

        column
    }
}

/// `ty` as a database reports it; `None` for one of which only the name is
/// known.
fn database_type<M>(ty: TypeState<M>, domains: &Domains) -> Option<DatabaseType> {
    let kind = match ty.body {
        TypeBody::Enum(labels) => {
            DatabaseTypeKind::Enum(labels.into_iter().map(|l| l.name).collect())
        }
        TypeBody::Composite(fields) => {
            DatabaseTypeKind::Composite(fields.into_iter().map(|f| domains.field(f)).collect())
        }
        TypeBody::Domain(base) => DatabaseTypeKind::Domain(Box::new(base.column)),
        TypeBody::Other => return None,
    };

    Some(DatabaseType {
        schema: ty.ty.schema,
        comment: ty.comment,
        docs: ty.docs,
        ..DatabaseType::new(ty.ty.name, kind)
    })
}

/// A table as `engine` reports it. SQLite names neither unique nor foreign
/// keys, and makes a lone `INTEGER` key column the rowid, which it assigns. SQL
/// can keep it from that, so a column of SQL already says whether it is.
fn database_table<M>(engine: Engine, table: TableState<M>, domains: &Domains) -> DatabaseTable {
    let named = engine != Engine::Sqlite;
    let primary_key = table.primary_key().to_vec();
    let rowid = match primary_key.as_slice() {
        [key] if engine == Engine::Sqlite => Some(key.as_str()),
        _ => None,
    };
    let columns = table
        .columns
        .into_iter()
        .map(|state| {
            let planned = state.origin == Origin::Step;
            let mut column = domains.column(state);

            if engine == Engine::Sqlite && planned {
                let alias = rowid.is_some_and(|key| {
                    key.eq_ignore_ascii_case(&column.name)
                        && column.declared.eq_ignore_ascii_case("INTEGER")
                });

                column.supplied = match column.supplied {
                    _ if alias => Some(Supplied::Identity),
                    Some(Supplied::Identity) => None,
                    supplied => supplied,
                };
            }

            column
        })
        .collect();
    let uniques = table
        .constraints
        .into_iter()
        .filter(|constraint| constraint.kind == KeyKind::Unique)
        .map(|constraint| DatabaseUnique {
            name: constraint.name.filter(|_| named),
            ..DatabaseUnique::new(constraint.columns)
        })
        .collect();

    DatabaseTable {
        schema: table.schema,
        columns,
        primary_key,
        foreign_keys: table.foreign_keys.into_iter().map(|own| own.key).collect(),
        uniques,
        indexes: table.indexes.into_iter().map(|index| index.index).collect(),
        comment: table.comment,
        docs: table.docs,
        ..DatabaseTable::new(table.name)
    }
}
