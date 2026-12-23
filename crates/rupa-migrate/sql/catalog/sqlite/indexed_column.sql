CASE x.cid
    WHEN -1 THEN (SELECT k.name FROM pragma_table_xinfo(t.name, 'main') AS k WHERE k.pk > 0)
    ELSE x.name
END
