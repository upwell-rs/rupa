SELECT COUNT(*)
FROM _rupa_migrations
WHERE (kind IN ('up', 'snapshot') AND status IN ('applied', 'recovered')) OR kind = 'adopt'
