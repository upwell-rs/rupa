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
ORDER BY t.oid, c.relname, p.position
