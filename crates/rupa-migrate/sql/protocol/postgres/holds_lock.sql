SELECT EXISTS (
    SELECT 1 FROM pg_catalog.pg_locks
    WHERE locktype = 'advisory' AND pid = pg_catalog.pg_backend_pid() AND granted
      AND objsubid = 1 AND classid::bigint = $1 AND objid::bigint = $2
)
