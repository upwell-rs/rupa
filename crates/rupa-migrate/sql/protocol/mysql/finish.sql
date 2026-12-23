UPDATE _rupa_migrations
SET status = ?, reason = ?, evidence = ?, finished_at = CURRENT_TIMESTAMP(6)
WHERE id = ? AND kind IN ('up', 'down', 'snapshot') AND status = 'running'
