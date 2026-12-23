,
       NULL, NULL, NULL, NULL, NULL, -i.seq
FROM tables AS t CROSS JOIN pragma_index_list(t.name, 'main') AS i
CROSS JOIN pragma_index_xinfo(i.name, 'main') AS x
WHERE i.origin = 'u' AND x.key = 1
UNION ALL
SELECT NULL, t.name, 'foreign', NULL, f.seq + 1, f."from",
       NULL, f."table", f."to", f.on_update, f.on_delete, -f.id
FROM tables AS t CROSS JOIN pragma_foreign_key_list(t.name, 'main') AS f
ORDER BY 2, 3, 12, 5
