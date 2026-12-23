UPDATE main._rupa_migrations
SET owner = ?1
WHERE kind = 'init' AND owner IS NULL
