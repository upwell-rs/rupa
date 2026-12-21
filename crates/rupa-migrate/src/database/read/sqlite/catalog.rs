//! SQLite's catalog: the schema table and the pragma functions, for `main`.

use super::definition::Definition;
use crate::database::read::rows::IndexRow;
use crate::database::read::{Queries, ReadError};
use crate::{DatabaseTable, Engine};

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
    columns: &[TABLES, "
        SELECT 0, NULL, t.name, c.name, c.type, 1, NULL, NULL, 0,
               c.\"notnull\" = 0 AND c.pk = 0,
               CASE
                   WHEN c.hidden IN (2, 3) THEN 'computed'
                   WHEN c.pk > 0 AND t.wr = 0 AND NOT EXISTS (
                       SELECT 1 FROM pragma_index_list(t.name, 'main') AS i WHERE i.origin = 'pk'
                   ) THEN 'identity'
                   WHEN upper(trim(c.dflt_value, '( )')) = 'NULL' THEN NULL
                   WHEN c.dflt_value IS NOT NULL THEN 'default'
               END,
               NULL
        FROM tables AS t CROSS JOIN pragma_table_xinfo(t.name, 'main') AS c
        WHERE c.hidden <> 1
        ORDER BY t.name, c.cid"],
    keys: &[TABLES, "
        SELECT NULL, t.name AS owner, 'primary', NULL, c.pk AS position, c.name,
               NULL, NULL, NULL, NULL, NULL, 0 AS declared
        FROM tables AS t CROSS JOIN pragma_table_xinfo(t.name, 'main') AS c
        WHERE c.pk > 0
        UNION ALL
        SELECT NULL, t.name, 'unique', NULL, x.seqno + 1, ", INDEXED, ",
               NULL, NULL, NULL, NULL, NULL, -i.seq
        FROM tables AS t CROSS JOIN pragma_index_list(t.name, 'main') AS i
        CROSS JOIN pragma_index_xinfo(i.name, 'main') AS x
        WHERE i.origin = 'u' AND x.key = 1
        UNION ALL
        SELECT NULL, t.name, 'foreign', NULL, f.seq + 1, f.\"from\",
               NULL, f.\"table\", f.\"to\", f.on_update, f.on_delete, -f.id
        FROM tables AS t CROSS JOIN pragma_foreign_key_list(t.name, 'main') AS f
        ORDER BY 2, 3, 12, 5"],
    indexes: &[TABLES, "
        SELECT NULL, t.name, i.name, i.\"unique\", x.seqno + 1, ", INDEXED, ", NULL, NULL, NULL,
               CASE WHEN x.seqno = 0 AND (i.partial OR EXISTS (
                   SELECT 1 FROM pragma_index_xinfo(i.name, 'main') AS e WHERE e.cid = -2
               )) THEN (
                   SELECT s.sql FROM main.sqlite_schema AS s WHERE s.type = 'index' AND s.name = i.name
               ) END
        FROM tables AS t CROSS JOIN pragma_index_list(t.name, 'main') AS i
        CROSS JOIN pragma_index_xinfo(i.name, 'main') AS x
        WHERE i.origin = 'c' AND x.key = 1
        ORDER BY t.name, i.name, x.seqno"],
};

/// The tables of `main` that are neither SQLite's, rupa's nor a virtual
/// table's storage.
const TABLES: &str = "
        WITH tables AS (
            SELECT l.name, l.wr
            FROM pragma_table_list AS l
            WHERE l.schema = 'main' AND l.type IN ('table', 'virtual')
              AND lower(substr(l.name, 1, 7)) <> 'sqlite_'
              AND lower(substr(l.name, 1, 6)) <> '_rupa_'
        )
        ";

/// The name of the indexed column `x`, `NULL` for an expression.
const INDEXED: &str = "CASE x.cid
                   WHEN -1 THEN (SELECT k.name FROM pragma_table_xinfo(t.name, 'main') AS k WHERE k.pk > 0)
                   ELSE x.name
               END";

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

/// Writes every foreign key's table and columns as they are declared, and
/// names the primary key where a key leaves the columns out: SQLite reports
/// the reference as it was written, in any case.
pub(in crate::database::read) fn resolve_references(tables: &mut [DatabaseTable]) {
    for at in 0..tables.len() {
        let mut foreign_keys = std::mem::take(&mut tables[at].foreign_keys);

        for foreign_key in &mut foreign_keys {
            let Some(referenced) = tables
                .iter()
                .find(|table| table.name.eq_ignore_ascii_case(&foreign_key.table))
            else {
                continue;
            };

            foreign_key.table.clone_from(&referenced.name);

            if foreign_key.references.is_empty() {
                foreign_key.references.clone_from(&referenced.primary_key);
            }

            for column in &mut foreign_key.references {
                if let Some(declared) = referenced
                    .columns
                    .iter()
                    .find(|declared| declared.name.eq_ignore_ascii_case(column))
                {
                    column.clone_from(&declared.name);
                }
            }
        }

        tables[at].foreign_keys = foreign_keys;
    }
}
