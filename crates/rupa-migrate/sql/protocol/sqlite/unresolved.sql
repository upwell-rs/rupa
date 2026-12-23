SELECT id
FROM main._rupa_migrations
WHERE kind IN ('up', 'down', 'snapshot') AND status = 'running' AND policy = 'nontransactional'
ORDER BY id
LIMIT 1
