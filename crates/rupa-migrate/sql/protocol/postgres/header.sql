SELECT stream, scheme,
       (SELECT pg_catalog.min(id) FROM {journal}
        WHERE kind IN ('up', 'down', 'snapshot') AND status = 'running' AND policy = 'nontransactional')
FROM {journal}
WHERE kind = 'init'
