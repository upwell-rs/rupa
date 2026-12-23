SELECT id, version, checksum, policy, kind, undoes
FROM {journal}
WHERE kind IN ('up', 'down', 'snapshot') AND status = 'running'
ORDER BY id
