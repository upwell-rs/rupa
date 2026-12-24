SELECT id, version, checksum, policy, kind, undoes
FROM main._rupa_migrations
WHERE kind IN ('up', 'down', 'snapshot') AND status = 'running'
ORDER BY id
