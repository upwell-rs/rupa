SELECT name
FROM main.sqlite_schema
WHERE substr(lower(name), 1, 6) = '_rupa_'
