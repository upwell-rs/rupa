INSERT INTO {journal} (kind, version, checksum, policy, status, undoes)
VALUES ($1, $2, $3, $4, 'running', $5)
RETURNING id
