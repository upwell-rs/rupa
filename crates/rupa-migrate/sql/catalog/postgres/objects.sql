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
ORDER BY p.oid, a.position)
