SELECT count(*), coalesce(sum(checksum_format = ?1), 0)
FROM main._rupa_migrations
WHERE kind = 'init'
