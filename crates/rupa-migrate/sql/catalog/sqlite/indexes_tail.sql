, NULL, NULL, NULL,
       CASE WHEN x.seqno = 0 AND (i.partial OR EXISTS (
           SELECT 1 FROM pragma_index_xinfo(i.name, 'main') AS e WHERE e.cid = -2
       )) THEN (
           SELECT s.sql FROM main.sqlite_schema AS s WHERE s.type = 'index' AND s.name = i.name
       ) END
FROM tables AS t CROSS JOIN pragma_index_list(t.name, 'main') AS i
CROSS JOIN pragma_index_xinfo(i.name, 'main') AS x
WHERE i.origin = 'c' AND x.key = 1
ORDER BY t.name, i.name, x.seqno
