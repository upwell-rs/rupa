WITH tables AS (
    SELECT l.name, l.wr
    FROM pragma_table_list AS l
    WHERE l.schema = 'main' AND l.type IN ('table', 'virtual')
      AND lower(substr(l.name, 1, 7)) <> 'sqlite_'
      AND lower(substr(l.name, 1, 6)) <> '_rupa_'
)
