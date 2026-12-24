SELECT count(*)
FROM main.sqlite_schema
WHERE substr(lower(name), 1, 7) != 'sqlite_'
