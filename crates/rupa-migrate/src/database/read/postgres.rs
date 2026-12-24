//! PostgreSQL's catalog: `pg_catalog`, for every schema that isn't the
//! system's.

use super::Queries;
use crate::Engine;

/// The queries of PostgreSQL. Everything is cast to what the rows hold.
///
/// An operator that fits its operands' types exactly wins over one of
/// `pg_catalog` that needs a conversion, whatever schema of the search path it
/// is in. So the operands here have types `pg_catalog` has the operator for;
/// elsewhere the operator is qualified.
pub(super) const QUERIES: Queries = Queries {
    engine: Engine::Postgres,
    namespace: &["SELECT pg_catalog.current_schema()::text"],
    types: Some(&[
        "WITH ",
        TYPES,
        include_str!("../../../sql/catalog/postgres/types.sql"),
    ]),
    labels: Some(&[
        "WITH ",
        TYPES,
        include_str!("../../../sql/catalog/postgres/labels.sql"),
    ]),
    tables: &[
        "WITH ",
        TABLES,
        include_str!("../../../sql/catalog/postgres/tables.sql"),
    ],
    columns: &[
        "WITH RECURSIVE ",
        TABLES,
        ", ",
        TYPES,
        ", ",
        FIELDS,
        include_str!("../../../sql/catalog/postgres/columns.sql"),
    ],
    keys: &[
        "WITH ",
        TABLES,
        include_str!("../../../sql/catalog/postgres/keys_head.sql"),
        ACTIONS,
        ", CASE k.confdeltype\n",
        ACTIONS,
        include_str!("../../../sql/catalog/postgres/keys_tail.sql"),
    ],
    indexes: &[
        "WITH ",
        TABLES,
        include_str!("../../../sql/catalog/postgres/indexes.sql"),
    ],
    objects: &[
        "WITH ",
        NAMESPACES,
        ", ",
        MEMBERS,
        include_str!("../../../sql/catalog/postgres/objects.sql"),
    ],
};

/// The schemas that aren't the system's, by the name a schema has here.
const NAMESPACES: &str = include_str!("../../../sql/catalog/postgres/namespaces_cte.sql");

/// What an extension owns, or something else made for itself, such as the
/// functions of a range type.
const MEMBERS: &str = include_str!("../../../sql/catalog/postgres/members_cte.sql");

/// The tables, partitions and foreign tables included, that are neither the
/// system's, rupa's nor an extension's.
const TABLES: &str = include_str!("../../../sql/catalog/postgres/tables_cte.sql");

/// The enum, composite and domain types that are neither the system's nor an
/// extension's. A table's own row type is not one of them.
const TYPES: &str = include_str!("../../../sql/catalog/postgres/types_cte.sql");

/// The columns of the tables, the attributes of the composite types and the
/// bases of the domains. A `NOT NULL` that existing rows were never checked
/// against doesn't count.
///
/// A domain refuses `NULL` if any domain under it does, but its default is its
/// own: PostgreSQL copies the one under it when the domain is created. A
/// column without a default takes its domain's, an attribute doesn't. An
/// explicit `DEFAULT NULL` supplies nothing.
///
/// Only domain types are walked. Without that limit the planner expects so
/// many rows that the query costs enough to start the JIT, which then takes
/// far longer than the read.
const FIELDS: &str = include_str!("../../../sql/catalog/postgres/fields_cte.sql");

/// Spells a referential action as SQL does. Keys that aren't foreign have
/// none.
const ACTIONS: &str = include_str!("../../../sql/catalog/postgres/referential_actions.sql");
