tables AS (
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
)
