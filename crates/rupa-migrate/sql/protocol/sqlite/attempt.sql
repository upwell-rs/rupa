SELECT version, checksum, status, kind
FROM main._rupa_migrations
WHERE id = ?1 AND kind IN ('up', 'down', 'snapshot')
