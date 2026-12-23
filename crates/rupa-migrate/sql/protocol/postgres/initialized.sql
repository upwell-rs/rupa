SELECT pg_catalog.count(*)
FROM {journal}
WHERE (kind IN ('up', 'snapshot') AND status IN ('applied', 'recovered')) OR kind = 'adopt'
