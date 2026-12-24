SELECT attempt.id, attempt.version, attempt.checksum,
       (SELECT pg_catalog.count(*) FROM {journal} AS part
        WHERE part.kind = 'covered' AND part.status = 'part'
          AND part.version = attempt.version
          AND NOT EXISTS (
              SELECT 1 FROM {journal} AS settled
              WHERE settled.kind = 'up' AND settled.version = part.version
                AND settled.id >= part.covered_by
                AND settled.status IN ('applied', 'recovered', 'abandoned')))
FROM {journal} AS attempt
WHERE attempt.kind = 'up' AND attempt.status IN ('running', 'failed', 'rolled_back')
  AND NOT EXISTS (
      SELECT 1 FROM {journal} AS later
      WHERE later.kind = 'up' AND later.id > attempt.id)
