SELECT id, version, checksum, status
FROM main._rupa_migrations AS installed
WHERE kind = 'up' AND status IN ('applied', 'recovered')
  AND NOT EXISTS (
      SELECT 1 FROM main._rupa_migrations AS reversal
      WHERE reversal.kind = 'down' AND reversal.undoes = installed.id
        AND reversal.status IN ('applied', 'recovered'))
ORDER BY id
