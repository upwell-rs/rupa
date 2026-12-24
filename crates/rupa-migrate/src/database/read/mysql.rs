//! MySQL's catalog: `information_schema`, for the selected database.

use super::Queries;
use crate::Engine;

/// The queries of MySQL. Text is cast, because parts of the catalog are
/// reported as binary strings.
pub(super) const QUERIES: Queries = Queries {
    engine: Engine::MySql,
    namespace: &["SELECT CAST(DATABASE() AS CHAR)"],
    types: None,
    labels: None,
    tables: &[
        include_str!("../../../sql/catalog/mysql/tables.sql"),
        TABLES,
    ],
    columns: &[
        include_str!("../../../sql/catalog/mysql/columns.sql"),
        TABLES,
        "ORDER BY c.TABLE_NAME, c.ORDINAL_POSITION",
    ],
    keys: &[
        include_str!("../../../sql/catalog/mysql/keys.sql"),
        TABLES,
        "ORDER BY k.TABLE_NAME, k.CONSTRAINT_NAME, k.ORDINAL_POSITION",
    ],
    indexes: &[
        include_str!("../../../sql/catalog/mysql/indexes.sql"),
        TABLES,
        "ORDER BY s.TABLE_NAME, s.INDEX_NAME, s.SEQ_IN_INDEX",
    ],
    objects: &[include_str!("../../../sql/catalog/mysql/objects.sql")],
};

/// The tables of the selected database that are not rupa's.
const TABLES: &str = include_str!("../../../sql/catalog/mysql/base_tables_filter.sql");
