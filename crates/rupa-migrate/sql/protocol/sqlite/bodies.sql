SELECT name, sql
FROM main.sqlite_schema
WHERE type IN ('trigger', 'view')
