SELECT version, checksum, status, kind
FROM {journal}
WHERE id = $1 AND kind IN ('up', 'down', 'snapshot')
FOR UPDATE
