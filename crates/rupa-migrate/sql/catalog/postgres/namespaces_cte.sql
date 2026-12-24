namespaces AS (
    SELECT n.oid, n.nspname AS name,
           NULLIF(n.nspname, pg_catalog.current_schema())::text AS schema
    FROM pg_catalog.pg_namespace n
    WHERE n.nspname <> 'information_schema' AND pg_catalog.left(n.nspname, 3) <> 'pg_'
)
