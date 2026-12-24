SELECT t.schema, t.name,
       CASE t.kind WHEN 'e' THEN 'enum' WHEN 'c' THEN 'composite' ELSE 'domain' END,
       pg_catalog.obj_description(t.oid, 'pg_type')
FROM types t
