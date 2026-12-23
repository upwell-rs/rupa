SELECT s.type, NULL, s.name, 0, NULL, CASE s.type WHEN 'trigger' THEN s.tbl_name END
FROM main.sqlite_schema AS s
WHERE s.type IN ('view', 'trigger')
  AND lower(substr(s.name, 1, 6)) <> '_rupa_'
  AND lower(substr(s.tbl_name, 1, 6)) <> '_rupa_'
