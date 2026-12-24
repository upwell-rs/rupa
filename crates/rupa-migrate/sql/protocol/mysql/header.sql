SELECT stream, scheme,
       (SELECT MIN(id) FROM _rupa_migrations WHERE kind IN ('up', 'down', 'snapshot') AND status = 'running')
FROM _rupa_migrations
WHERE kind = 'init'
