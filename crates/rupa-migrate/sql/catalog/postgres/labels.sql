SELECT t.schema, t.name, l.enumlabel::text
FROM types t
JOIN pg_catalog.pg_enum l ON l.enumtypid = t.oid
ORDER BY l.enumsortorder
