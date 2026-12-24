//! The queries each engine answers, all with the same rows.

use rupa_core::DialectId;
use rupa_core::builder::{RawBuilder, raw};
use rupa_core::dialect::Postgres;

use super::{ReadError, mysql, postgres, sqlite};
use crate::Engine;

#[cfg(test)]
mod tests;

/// The queries that read an engine's catalog, each as fragments of one
/// statement. Engines without declared types have no `types` and `labels`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Queries {
    pub(crate) engine: Engine,
    /// The namespace the connection selected, as one nullable text.
    pub(crate) namespace: &'static [&'static str],
    pub(crate) types: Option<&'static [&'static str]>,
    pub(crate) labels: Option<&'static [&'static str]>,
    pub(crate) tables: &'static [&'static str],
    pub(crate) columns: &'static [&'static str],
    pub(crate) keys: &'static [&'static str],
    pub(crate) indexes: &'static [&'static str],
    pub(crate) objects: &'static [&'static str],
}

/// The queries for the engine that speaks `dialect`.
pub(crate) fn queries<E: std::error::Error>(
    dialect: DialectId,
) -> Result<&'static Queries, ReadError<E>> {
    match dialect {
        DialectId::Postgres => Ok(&postgres::QUERIES),
        DialectId::MySql => Ok(&mysql::QUERIES),
        DialectId::Sqlite => Ok(&sqlite::QUERIES),
        other => Err(ReadError::Dialect(other)),
    }
}

/// The statement written as `fragments`, as a read sends it.
pub(crate) fn statement(fragments: &[&'static str]) -> RawBuilder {
    fragments
        .iter()
        .fold(raw(), |query, fragment| query.sql(fragment))
}

/// The text of each statement a read sends PostgreSQL, by name, for tests of
/// what the server makes of them. Not public API.
pub fn postgres_statements() -> Vec<(&'static str, String)> {
    let Queries {
        engine: _,
        namespace,
        types,
        labels,
        tables,
        columns,
        keys,
        indexes,
        objects,
    } = postgres::QUERIES;
    let statements = [
        ("namespace", Some(namespace)),
        ("types", types),
        ("labels", labels),
        ("tables", Some(tables)),
        ("columns", Some(columns)),
        ("keys", Some(keys)),
        ("indexes", Some(indexes)),
        ("objects", Some(objects)),
    ];

    statements
        .into_iter()
        .filter_map(|(name, fragments)| {
            let query = statement(fragments?).affected();
            let rendered =
                rupa_sql::render_query(&query, &Postgres).expect("static SQL renders unchanged");

            Some((name, rendered.sql))
        })
        .collect()
}
