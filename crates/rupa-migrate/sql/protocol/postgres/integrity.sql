SELECT
    (SELECT pg_catalog.count(*) FROM pg_catalog.pg_class c
     JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
     WHERE n.nspname = $1 AND pg_catalog.left(pg_catalog.lower(c.relname), 6) = '_rupa_'
       AND c.relname NOT IN ({relations})),
    (SELECT pg_catalog.count(*) FROM pg_catalog.pg_trigger t
     JOIN pg_catalog.pg_class c ON c.oid = t.tgrelid
     JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
     WHERE n.nspname = $1 AND c.relname = '{table}' AND NOT t.tgisinternal),
    (SELECT pg_catalog.count(*) FROM {journal} WHERE kind = 'init'),
    (SELECT pg_catalog.count(*) FROM {journal} WHERE kind = 'init' AND checksum_format = $2)
