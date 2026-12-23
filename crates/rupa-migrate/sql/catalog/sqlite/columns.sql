SELECT 0, NULL, t.name, c.name, c.type, 1, NULL, NULL, 0,
       c."notnull" = 0 AND c.pk = 0,
       CASE
           WHEN c.hidden IN (2, 3) THEN 'computed'
           WHEN c.pk > 0 AND t.wr = 0 AND NOT EXISTS (
               SELECT 1 FROM pragma_index_list(t.name, 'main') AS i WHERE i.origin = 'pk'
           ) THEN 'identity'
           WHEN upper(trim(c.dflt_value, '( )')) = 'NULL' THEN NULL
           WHEN c.dflt_value IS NOT NULL THEN 'default'
       END,
       NULL
FROM tables AS t CROSS JOIN pragma_table_xinfo(t.name, 'main') AS c
WHERE c.hidden <> 1
ORDER BY t.name, c.cid
