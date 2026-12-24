INSERT INTO {journal} (kind, version, reason, evidence)
VALUES ('adopt', $1, $2, $3)
RETURNING id
