UPDATE main._rupa_migrations
SET owner = NULL
WHERE kind = 'init' AND owner = ?1
