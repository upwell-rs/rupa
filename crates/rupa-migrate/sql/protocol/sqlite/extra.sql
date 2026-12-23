SELECT count(*)
FROM main.sqlite_schema
WHERE (substr(lower(name), 1, 6) = '_rupa_' OR tbl_name = '_rupa_migrations')
  AND name <> '_rupa_migrations'
