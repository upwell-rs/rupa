//! MySQL's catalog: `information_schema`, for the selected database.

use super::Queries;
use crate::{DatabaseIndex, DatabaseIndexPart, DatabaseTable, DatabaseUnique, Engine};

/// The queries of MySQL. Text is cast, because parts of the catalog are
/// reported as binary strings.
pub(super) const QUERIES: Queries = Queries {
    engine: Engine::MySql,
    namespace: &["SELECT CAST(DATABASE() AS CHAR)"],
    types: None,
    labels: None,
    tables: &["
        SELECT NULL, CAST(t.TABLE_NAME AS CHAR), CAST(NULLIF(t.TABLE_COMMENT, '') AS CHAR)
        FROM information_schema.TABLES AS t", TABLES],
    columns: &["
        SELECT 0, NULL, CAST(c.TABLE_NAME AS CHAR), CAST(c.COLUMN_NAME AS CHAR),
               CAST(c.COLUMN_TYPE AS CHAR), 1, NULL, NULL, 0, c.IS_NULLABLE = 'YES',
               CASE
                   WHEN c.EXTRA LIKE '%auto_increment%' THEN 'identity'
                   WHEN c.EXTRA LIKE '%VIRTUAL GENERATED%' OR c.EXTRA LIKE '%STORED GENERATED%' THEN 'computed'
                   WHEN c.COLUMN_DEFAULT = 'NULL' AND c.EXTRA LIKE '%DEFAULT_GENERATED%' THEN NULL
                   WHEN c.COLUMN_DEFAULT IS NOT NULL THEN 'default'
               END,
               CAST(NULLIF(c.COLUMN_COMMENT, '') AS CHAR)
        FROM information_schema.TABLES AS t
        JOIN information_schema.COLUMNS AS c
          ON c.TABLE_SCHEMA = t.TABLE_SCHEMA AND c.TABLE_NAME = t.TABLE_NAME", TABLES, "
        ORDER BY c.TABLE_NAME, c.ORDINAL_POSITION"],
    keys: &["
        SELECT NULL, CAST(k.TABLE_NAME AS CHAR),
               IF(k.REFERENCED_TABLE_NAME IS NULL, 'primary', 'foreign'),
               CAST(k.CONSTRAINT_NAME AS CHAR), CAST(k.ORDINAL_POSITION AS SIGNED),
               CAST(k.COLUMN_NAME AS CHAR),
               CAST(NULLIF(k.REFERENCED_TABLE_SCHEMA, DATABASE()) AS CHAR),
               CAST(k.REFERENCED_TABLE_NAME AS CHAR), CAST(k.REFERENCED_COLUMN_NAME AS CHAR),
               CAST(r.UPDATE_RULE AS CHAR), CAST(r.DELETE_RULE AS CHAR)
        FROM information_schema.TABLES AS t
        JOIN information_schema.KEY_COLUMN_USAGE AS k
          ON k.TABLE_SCHEMA = t.TABLE_SCHEMA AND k.TABLE_NAME = t.TABLE_NAME
         AND (k.CONSTRAINT_NAME = 'PRIMARY' OR k.REFERENCED_TABLE_NAME IS NOT NULL)
        LEFT JOIN information_schema.REFERENTIAL_CONSTRAINTS AS r
          ON r.CONSTRAINT_SCHEMA = k.CONSTRAINT_SCHEMA AND r.TABLE_NAME = k.TABLE_NAME
         AND r.CONSTRAINT_NAME = k.CONSTRAINT_NAME", TABLES, "
        ORDER BY k.TABLE_NAME, k.CONSTRAINT_NAME, k.ORDINAL_POSITION"],
    indexes: &["
        SELECT NULL, CAST(s.TABLE_NAME AS CHAR), CAST(s.INDEX_NAME AS CHAR), s.NON_UNIQUE = 0,
               CAST(s.SEQ_IN_INDEX AS SIGNED), CAST(s.COLUMN_NAME AS CHAR),
               IF(s.INDEX_TYPE = 'SPATIAL', NULL, CAST(s.SUB_PART AS SIGNED)),
               CAST(s.EXPRESSION AS CHAR), NULL, NULL
        FROM information_schema.TABLES AS t
        JOIN information_schema.STATISTICS AS s
          ON s.TABLE_SCHEMA = t.TABLE_SCHEMA AND s.TABLE_NAME = t.TABLE_NAME
         AND s.INDEX_NAME <> 'PRIMARY'", TABLES, "
        ORDER BY s.TABLE_NAME, s.INDEX_NAME, s.SEQ_IN_INDEX"],
};

/// The tables of the selected database that are not rupa's.
const TABLES: &str = "
        WHERE t.TABLE_SCHEMA = DATABASE() AND t.TABLE_TYPE = 'BASE TABLE'
          AND LEFT(LOWER(t.TABLE_NAME), 6) <> '_rupa_'";

/// Moves every unique index over whole columns to the unique constraints:
/// MySQL makes an index of either and doesn't remember which it was.
pub(super) fn separate_uniques(tables: &mut [DatabaseTable]) {
    for table in tables {
        for index in std::mem::take(&mut table.indexes) {
            match unique_columns(index) {
                Ok(unique) => table.uniques.push(unique),
                Err(index) => table.indexes.push(index),
            }
        }
    }
}

/// The unique constraint `index` is, or the index back if it isn't one.
fn unique_columns(index: DatabaseIndex) -> Result<DatabaseUnique, DatabaseIndex> {
    let whole = |part: &DatabaseIndexPart| matches!(part, DatabaseIndexPart::Column(_));

    if !index.unique || !index.parts.iter().all(whole) {
        return Err(index);
    }

    let columns = index
        .parts
        .into_iter()
        .filter_map(|part| match part {
            DatabaseIndexPart::Column(column) => Some(column),
            _ => None,
        })
        .collect();

    Ok(DatabaseUnique {
        name: Some(index.name),
        ..DatabaseUnique::new(columns)
    })
}
