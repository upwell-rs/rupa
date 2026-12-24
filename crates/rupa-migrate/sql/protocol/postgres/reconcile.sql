UPDATE {journal}
SET status = 'rolled_back', finished_at = pg_catalog.clock_timestamp()
WHERE kind IN ('up', 'down', 'snapshot') AND status = 'running' AND policy = 'transactional'
RETURNING id
