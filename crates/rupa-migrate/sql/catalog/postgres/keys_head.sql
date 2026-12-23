SELECT t.schema, t.name,
       CASE k.contype WHEN 'p' THEN 'primary' WHEN 'u' THEN 'unique' ELSE 'foreign' END,
       k.conname::text, c.position::int8, a.attname::text,
       NULLIF(rn.nspname, pg_catalog.current_schema())::text, r.relname::text, ra.attname::text,
       CASE k.confupdtype
