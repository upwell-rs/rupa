SELECT attempt.id, attempt.version, attempt.checksum,
       (SELECT count(*) FROM main._rupa_migrations AS part
        WHERE part.kind = 'covered' AND part.status = 'part'
          AND part.version = attempt.version
          AND NOT EXISTS (
              SELECT 1 FROM main._rupa_migrations AS settled
              WHERE settled.kind = 'up' AND settled.version = part.version
                AND settled.id >= part.covered_by
                AND settled.status IN ('applied', 'recovered', 'abandoned')))
FROM main._rupa_migrations AS attempt
WHERE attempt.kind = 'up' AND attempt.status IN ('running', 'failed', 'rolled_back')
  AND NOT EXISTS (
      SELECT 1 FROM main._rupa_migrations AS later
      WHERE later.kind = 'up' AND later.id > attempt.id)
