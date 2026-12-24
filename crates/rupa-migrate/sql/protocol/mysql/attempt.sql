SELECT version, checksum, status, kind
FROM _rupa_migrations
WHERE id = ? AND kind IN ('up', 'down', 'snapshot')
FOR UPDATE
