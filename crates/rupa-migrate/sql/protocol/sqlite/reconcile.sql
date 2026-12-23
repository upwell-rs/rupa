UPDATE main._rupa_migrations
SET status = 'rolled_back', finished_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
WHERE kind IN ('up', 'down', 'snapshot') AND status = 'running' AND policy = 'transactional'
