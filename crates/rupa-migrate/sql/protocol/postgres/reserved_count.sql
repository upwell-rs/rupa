SELECT pg_catalog.count(*)
FROM pg_catalog.pg_class c
JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
WHERE n.nspname = $1 AND pg_catalog.left(pg_catalog.lower(c.relname), 6) = '_rupa_'
