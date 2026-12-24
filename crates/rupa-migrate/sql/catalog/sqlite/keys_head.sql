SELECT NULL, t.name AS owner, 'primary', NULL, c.pk AS position, c.name,
       NULL, NULL, NULL, NULL, NULL, 0 AS declared
FROM tables AS t CROSS JOIN pragma_table_xinfo(t.name, 'main') AS c
WHERE c.pk > 0
UNION ALL
SELECT NULL, t.name, 'unique', NULL, x.seqno + 1,
