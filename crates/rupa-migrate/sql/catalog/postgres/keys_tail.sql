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
ORDER BY t.oid, k.conname, c.position
