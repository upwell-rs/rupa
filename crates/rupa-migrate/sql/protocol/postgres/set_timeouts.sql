SELECT pg_catalog.set_config('statement_timeout',
           coalesce($1, pg_catalog.current_setting('statement_timeout')), false),
       pg_catalog.set_config('lock_timeout',
           coalesce($2, pg_catalog.current_setting('lock_timeout')), false)
