//! SQLite's catalog: the schema table and the pragma functions, for `main`.

use crate::Engine;
use crate::database::read::rows::IndexRow;
use crate::database::read::{Queries, ReadError};
use crate::database::sqlite::Definition;

/// The queries of SQLite.
///
/// A key column with no index of its own is the rowid, which SQLite
/// assigns. An index reports the rowid without a name, so its column is
/// looked up.
pub(in crate::database::read) const QUERIES: Queries = Queries {
    engine: Engine::Sqlite,
    namespace: &["SELECT 'main'"],
    types: None,
    labels: None,
    tables: &[TABLES, "SELECT NULL, t.name, NULL FROM tables AS t"],
    columns: &[
        TABLES,
        include_str!("../../../../sql/catalog/sqlite/columns.sql"),
    ],
    keys: &[
        TABLES,
        include_str!("../../../../sql/catalog/sqlite/keys_head.sql"),
        INDEXED,
        include_str!("../../../../sql/catalog/sqlite/keys_tail.sql"),
    ],
    indexes: &[
        TABLES,
        include_str!("../../../../sql/catalog/sqlite/indexes_head.sql"),
        INDEXED,
        include_str!("../../../../sql/catalog/sqlite/indexes_tail.sql"),
    ],
    objects: &[include_str!("../../../../sql/catalog/sqlite/objects.sql")],
};

/// The tables of `main` that are neither SQLite's, rupa's nor a virtual
/// table's storage.
const TABLES: &str = include_str!("../../../../sql/catalog/sqlite/tables_cte.sql");

/// The name of the indexed column `x`, `NULL` for an expression.
const INDEXED: &str = include_str!("../../../../sql/catalog/sqlite/indexed_column.sql");

/// Fills in the expressions and conditions of the indexes that have any,
/// from their stored definitions.
pub(in crate::database::read) fn complete_indexes<E: std::error::Error>(
    rows: &mut [IndexRow],
) -> Result<(), ReadError<E>> {
    for parts in rows.chunk_by_mut(|_, next| next.position != 1) {
        let Some(first) = parts.first_mut() else {
            continue;
        };
        let Some(sql) = first.definition.take() else {
            continue;
        };
        let definition = Definition::parse(&sql).map_err(|source| ReadError::Definition {
            index: first.name.clone(),
            source,
        })?;

        if definition.parts.len() != parts.len() {
            return Err(ReadError::Unexpected {
                object: parts[0].name.clone(),
                found: sql,
            });
        }

        for (row, text) in parts.iter_mut().zip(&definition.parts) {
            if row.column.is_none() {
                row.expression = Some((*text).to_owned());
            }
        }

        parts[0].predicate = definition.predicate.map(str::to_owned);
    }

    Ok(())
}
