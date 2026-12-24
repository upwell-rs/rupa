UPDATE main._rupa_migrations
SET status = ?2, reason = ?3, evidence = ?4,
    finished_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE id = ?1 AND kind IN ('up', 'down', 'snapshot') AND status = 'running'
