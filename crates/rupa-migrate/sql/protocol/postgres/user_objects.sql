SELECT (SELECT pg_catalog.count(*) FROM pg_catalog.pg_class c WHERE c.relnamespace = n.oid)
     + (SELECT pg_catalog.count(*) FROM pg_catalog.pg_proc p WHERE p.pronamespace = n.oid)
     + (SELECT pg_catalog.count(*) FROM pg_catalog.pg_type t
        WHERE t.typnamespace = n.oid AND t.typtype <> 'c' AND t.typcategory <> 'A')
FROM pg_catalog.pg_namespace n
WHERE n.nspname = $1
