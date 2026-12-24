SELECT id, version, checksum, status
FROM {journal} AS installed
WHERE kind = 'up' AND status IN ('applied', 'recovered')
  AND NOT EXISTS (
      SELECT 1 FROM {journal} AS reversal
      WHERE reversal.kind = 'down' AND reversal.undoes = installed.id
        AND reversal.status IN ('applied', 'recovered'))
ORDER BY id
