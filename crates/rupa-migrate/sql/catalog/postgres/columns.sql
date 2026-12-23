SELECT f.of_type::int4::int8, f.schema, f.owner, f.name,
       pg_catalog.format_type(f.type, f.modifier),
       (n.nspname = 'pg_catalog')::int4::int8, d.schema, d.name,
       (e.oid IS NOT NULL)::int4::int8, f.nullable::int4::int8, f.supplied, f.comment
FROM fields f
JOIN pg_catalog.pg_type t ON t.oid = f.type
JOIN pg_catalog.pg_namespace n ON n.oid = t.typnamespace
LEFT JOIN pg_catalog.pg_type e ON e.oid = t.typelem AND e.typarray = t.oid
LEFT JOIN types d ON d.oid = COALESCE(e.oid, t.oid)
ORDER BY f.position
