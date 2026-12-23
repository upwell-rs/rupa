SELECT t.schema, t.name, pg_catalog.obj_description(t.oid, 'pg_class')
FROM tables t
