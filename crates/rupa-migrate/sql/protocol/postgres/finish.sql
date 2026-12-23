UPDATE {journal}
SET status = $2, reason = $3, evidence = $4, finished_at = pg_catalog.clock_timestamp()
WHERE id = $1 AND kind IN ('up', 'down', 'snapshot') AND status = 'running'
