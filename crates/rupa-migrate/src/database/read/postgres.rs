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
    types: Some(&["WITH ", TYPES, "
        SELECT t.schema, t.name,
               CASE t.kind WHEN 'e' THEN 'enum' WHEN 'c' THEN 'composite' ELSE 'domain' END,
               pg_catalog.obj_description(t.oid, 'pg_type')
        FROM types t"]),
    labels: Some(&["WITH ", TYPES, "
        SELECT t.schema, t.name, l.enumlabel::text
        FROM types t
        JOIN pg_catalog.pg_enum l ON l.enumtypid = t.oid
        ORDER BY l.enumsortorder"]),
    tables: &["WITH ", TABLES, "
        SELECT t.schema, t.name, pg_catalog.obj_description(t.oid, 'pg_class')
        FROM tables t"],
    columns: &["WITH RECURSIVE ", TABLES, ", ", TYPES, ", ", FIELDS, "
        SELECT f.of_type::int4::int8, f.schema, f.owner, f.name,
               pg_catalog.format_type(f.type, f.modifier),
               (n.nspname = 'pg_catalog')::int4::int8, d.schema, d.name,
               (e.oid IS NOT NULL)::int4::int8, f.nullable::int4::int8, f.supplied, f.comment
        FROM fields f
        JOIN pg_catalog.pg_type t ON t.oid = f.type
        JOIN pg_catalog.pg_namespace n ON n.oid = t.typnamespace
        LEFT JOIN pg_catalog.pg_type e ON e.oid = t.typelem AND e.typarray = t.oid
        LEFT JOIN types d ON d.oid = COALESCE(e.oid, t.oid)
        ORDER BY f.position"],
    keys: &["WITH ", TABLES, "
        SELECT t.schema, t.name,
               CASE k.contype WHEN 'p' THEN 'primary' WHEN 'u' THEN 'unique' ELSE 'foreign' END,
               k.conname::text, c.position::int8, a.attname::text,
               NULLIF(rn.nspname, pg_catalog.current_schema())::text, r.relname::text, ra.attname::text,
               CASE k.confupdtype", ACTIONS, ",
               CASE k.confdeltype", ACTIONS, "
        FROM tables t
        JOIN pg_catalog.pg_constraint k ON k.conrelid = t.oid AND k.contype IN ('p', 'u', 'f')
        CROSS JOIN LATERAL ROWS FROM (pg_catalog.unnest(k.conkey), pg_catalog.unnest(k.confkey))
            WITH ORDINALITY AS c(attnum, referenced, position)
        JOIN pg_catalog.pg_attribute a ON a.attrelid = t.oid AND a.attnum = c.attnum
        LEFT JOIN pg_catalog.pg_class r ON r.oid = k.confrelid
        LEFT JOIN pg_catalog.pg_namespace rn ON rn.oid = r.relnamespace
        LEFT JOIN pg_catalog.pg_attribute ra ON ra.attrelid = r.oid AND ra.attnum = c.referenced
        WHERE NOT EXISTS (
            SELECT FROM pg_catalog.pg_constraint p
            WHERE p.oid = k.conparentid AND p.conrelid = k.conrelid
        )
        ORDER BY t.oid, k.conname, c.position"],
    indexes: &["WITH ", TABLES, "
        SELECT t.schema, t.name, c.relname::text, (i.indisunique AND i.indisvalid)::int4::int8,
               p.position::int8, a.attname::text, NULL::int8,
               CASE WHEN a.attname IS NULL
                   THEN pg_catalog.pg_get_indexdef(i.indexrelid, p.position, true)
               END,
               pg_catalog.pg_get_expr(i.indpred, i.indrelid, true), NULL::text
        FROM tables t
        JOIN pg_catalog.pg_index i ON i.indrelid = t.oid
        JOIN pg_catalog.pg_class c ON c.oid = i.indexrelid
        CROSS JOIN LATERAL pg_catalog.generate_series(1, i.indnkeyatts::int4) AS p(position)
        LEFT JOIN pg_catalog.pg_attribute a
          ON a.attrelid = t.oid AND a.attnum = i.indkey[p.position - 1] AND a.attnum <> 0
        WHERE NOT EXISTS (
            SELECT FROM pg_catalog.pg_constraint k
            WHERE k.conindid = i.indexrelid AND k.conrelid = t.oid AND k.contype IN ('p', 'u')
        )
        ORDER BY t.oid, c.relname, p.position"],
    objects: &["WITH ", NAMESPACES, ", ", MEMBERS, "
        SELECT 'schema', NULL::text, n.name::text, n.oid::int8, NULL::text, NULL::text
        FROM namespaces n
        WHERE n.name <> 'public' AND n.name IS DISTINCT FROM pg_catalog.current_schema()
          AND NOT EXISTS (
              SELECT FROM members m
              WHERE m.objid = n.oid
                AND m.classid = 'pg_catalog.pg_namespace'::pg_catalog.regclass::pg_catalog.oid
          )
        UNION ALL
        SELECT 'extension', NULL, e.extname::text, e.oid::int8, NULL, NULL
        FROM pg_catalog.pg_extension e
        WHERE e.extname <> 'plpgsql'
        UNION ALL
        SELECT CASE c.relkind WHEN 'v' THEN 'view' WHEN 'm' THEN 'materialized view' ELSE 'sequence' END,
               n.schema, c.relname::text, c.oid::int8, NULL, NULL
        FROM pg_catalog.pg_class c
        JOIN namespaces n ON n.oid = c.relnamespace
        WHERE c.relkind IN ('v', 'm', 'S')
          AND pg_catalog.left(pg_catalog.lower(c.relname), 6) <> '_rupa_'
          AND NOT EXISTS (
              SELECT FROM members m
              WHERE m.objid = c.oid
                AND m.classid = 'pg_catalog.pg_class'::pg_catalog.regclass::pg_catalog.oid
          )
          AND NOT EXISTS (
              SELECT FROM pg_catalog.pg_depend d
              WHERE d.classid = 'pg_catalog.pg_class'::pg_catalog.regclass::pg_catalog.oid
                AND d.objid = c.oid AND c.relkind = 'S'
                AND d.refclassid = 'pg_catalog.pg_class'::pg_catalog.regclass::pg_catalog.oid
                AND d.refobjsubid > 0 AND d.deptype IN ('a', 'i')
          )
        UNION ALL
        SELECT 'trigger', n.schema, t.tgname::text, t.oid::int8, NULL, c.relname::text
        FROM pg_catalog.pg_trigger t
        JOIN pg_catalog.pg_class c ON c.oid = t.tgrelid
        JOIN namespaces n ON n.oid = c.relnamespace
        WHERE NOT t.tgisinternal AND t.tgparentid = '0'
          AND pg_catalog.left(pg_catalog.lower(c.relname), 6) <> '_rupa_'
          AND NOT EXISTS (
              SELECT FROM members m
              WHERE (m.objid = t.oid
                AND m.classid = 'pg_catalog.pg_trigger'::pg_catalog.regclass::pg_catalog.oid)
                 OR (m.objid = c.oid
                AND m.classid = 'pg_catalog.pg_class'::pg_catalog.regclass::pg_catalog.oid)
          )
        UNION ALL
        (SELECT CASE p.prokind WHEN 'p' THEN 'procedure' WHEN 'a' THEN 'aggregate' ELSE 'function' END,
               n.schema, p.proname::text, p.oid::int8, pg_catalog.format_type(a.type, NULL), NULL
        FROM pg_catalog.pg_proc p
        JOIN namespaces n ON n.oid = p.pronamespace
        LEFT JOIN LATERAL pg_catalog.unnest(p.proargtypes::pg_catalog.oid[])
            WITH ORDINALITY AS a(type, position) ON true
        WHERE pg_catalog.left(pg_catalog.lower(p.proname), 6) <> '_rupa_'
          AND NOT EXISTS (
              SELECT FROM members m
              WHERE m.objid = p.oid
                AND m.classid = 'pg_catalog.pg_proc'::pg_catalog.regclass::pg_catalog.oid
          )
        ORDER BY p.oid, a.position)"],
};

/// The schemas that aren't the system's, by the name a schema has here.
const NAMESPACES: &str = "namespaces AS (
            SELECT n.oid, n.nspname AS name,
                   NULLIF(n.nspname, pg_catalog.current_schema())::text AS schema
            FROM pg_catalog.pg_namespace n
            WHERE n.nspname <> 'information_schema' AND pg_catalog.left(n.nspname, 3) <> 'pg_'
        )";

/// What an extension owns, or something else made for itself, such as the
/// functions of a range type.
const MEMBERS: &str = "members AS (
            SELECT d.classid, d.objid
            FROM pg_catalog.pg_depend d
            WHERE d.objsubid = 0 AND (d.deptype = 'e' OR (d.deptype = 'i'
              AND d.classid = 'pg_catalog.pg_proc'::pg_catalog.regclass::pg_catalog.oid))
        )";

/// The tables, partitions and foreign tables included, that are neither the
/// system's, rupa's nor an extension's.
const TABLES: &str = "tables AS (
            SELECT c.oid, c.relname::text AS name,
                   NULLIF(n.nspname, pg_catalog.current_schema())::text AS schema
            FROM pg_catalog.pg_class c
            JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
            WHERE c.relkind IN ('r', 'p', 'f')
              AND n.nspname <> 'information_schema' AND pg_catalog.left(n.nspname, 3) <> 'pg_'
              AND pg_catalog.left(pg_catalog.lower(c.relname), 6) <> '_rupa_'
              AND NOT EXISTS (
                  SELECT FROM pg_catalog.pg_depend d
                  WHERE d.classid = 'pg_catalog.pg_class'::pg_catalog.regclass::pg_catalog.oid
                    AND d.objid = c.oid AND d.objsubid = 0 AND d.deptype = 'e'
              )
        )";

/// The enum, composite and domain types that are neither the system's nor an
/// extension's. A table's own row type is not one of them.
const TYPES: &str = "types AS (
            SELECT t.oid, t.typname::text AS name, t.typtype AS kind, t.typrelid,
                   NULLIF(n.nspname, pg_catalog.current_schema())::text AS schema
            FROM pg_catalog.pg_type t
            JOIN pg_catalog.pg_namespace n ON n.oid = t.typnamespace
            LEFT JOIN pg_catalog.pg_class c ON c.oid = t.typrelid
            WHERE (t.typtype IN ('e', 'd') OR (t.typtype = 'c' AND c.relkind = 'c'))
              AND n.nspname <> 'information_schema' AND pg_catalog.left(n.nspname, 3) <> 'pg_'
              AND NOT EXISTS (
                  SELECT FROM pg_catalog.pg_depend d
                  WHERE d.classid = 'pg_catalog.pg_type'::pg_catalog.regclass::pg_catalog.oid
                    AND d.objid = t.oid AND d.deptype = 'e'
              )
        )";

/// The columns of the tables, the attributes of the composite types and the
/// bases of the domains. A `NOT NULL` that existing rows were never checked
/// against doesn't count.
///
/// A domain refuses `NULL` if any domain under it does, but its default is its
/// own: PostgreSQL copies the one under it when the domain is created. A
/// column without a default takes its domain's, an attribute doesn't. An
/// explicit `DEFAULT NULL` supplies nothing.
const FIELDS: &str = "owners AS (
            SELECT false AS of_type, oid, schema, name FROM tables
            UNION ALL
            SELECT true, typrelid, schema, name FROM types WHERE kind = 'c'
        ), domains AS (
            SELECT d.oid, d.typnotnull AS required,
                   CASE WHEN d.typdefault !~ '^NULL(::|$)' THEN 'default' END AS supplied
            FROM pg_catalog.pg_type d
            JOIN pg_catalog.pg_type b ON b.oid = d.typbasetype AND b.typtype <> 'd'
            UNION ALL
            SELECT d.oid, b.required OR d.typnotnull,
                   CASE WHEN d.typdefault !~ '^NULL(::|$)' THEN 'default' END
            FROM domains b
            JOIN pg_catalog.pg_type d ON d.typbasetype = b.oid
        ), fields AS (
            SELECT o.of_type, o.schema, o.name AS owner, a.attname::text AS name,
                   a.attnum AS position, a.atttypid AS type, a.atttypmod AS modifier,
                   d.required IS NOT TRUE AND (NOT a.attnotnull OR EXISTS (
                       SELECT FROM pg_catalog.pg_constraint k
                       WHERE k.conrelid = o.oid AND k.contype = 'n' AND NOT k.convalidated
                         AND k.conkey OPERATOR(pg_catalog.=) ARRAY[a.attnum]
                   )) AS nullable,
                   CASE
                       WHEN a.attidentity <> '' THEN 'identity'
                       WHEN a.attgenerated <> '' THEN 'computed'
                       WHEN pg_catalog.pg_get_expr(v.adbin, v.adrelid) ~ '^NULL(::|$)' THEN NULL
                       WHEN v.oid IS NOT NULL THEN 'default'
                       WHEN NOT o.of_type THEN d.supplied
                   END AS supplied,
                   pg_catalog.col_description(o.oid, a.attnum) AS comment
            FROM owners o
            JOIN pg_catalog.pg_attribute a
              ON a.attrelid = o.oid AND a.attnum > 0 AND NOT a.attisdropped
            LEFT JOIN pg_catalog.pg_attrdef v ON v.adrelid = o.oid AND v.adnum = a.attnum
            LEFT JOIN domains d ON d.oid = a.atttypid
            UNION ALL
            SELECT true, t.schema, t.name, t.name, 1, b.typbasetype, b.typtypmod, NOT b.typnotnull,
                   d.supplied, NULL
            FROM types t
            JOIN pg_catalog.pg_type b ON b.oid = t.oid
            JOIN domains d ON d.oid = t.oid
            WHERE t.kind = 'd'
        )";

/// Spells a referential action as SQL does. Keys that aren't foreign have
/// none.
const ACTIONS: &str = "
                   WHEN 'a' THEN 'NO ACTION' WHEN 'r' THEN 'RESTRICT' WHEN 'c' THEN 'CASCADE'
                   WHEN 'n' THEN 'SET NULL' WHEN 'd' THEN 'SET DEFAULT'
               END";
