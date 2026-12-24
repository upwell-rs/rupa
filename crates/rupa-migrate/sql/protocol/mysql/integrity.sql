SELECT
    (SELECT COUNT(*) FROM information_schema.tables
     WHERE table_schema = DATABASE() AND LEFT(LOWER(table_name), 6) = '_rupa_'
       AND table_name <> '_rupa_migrations'),
    (SELECT COUNT(*) FROM information_schema.tables
     WHERE table_schema = DATABASE() AND table_name = '_rupa_migrations'
       AND engine <> 'InnoDB'),
    (SELECT COUNT(*) FROM information_schema.triggers
     WHERE event_object_schema = DATABASE()
       AND LEFT(LOWER(event_object_table), 6) = '_rupa_'),
    (SELECT COUNT(*) FROM _rupa_migrations WHERE kind = 'init'),
    (SELECT COUNT(*) FROM _rupa_migrations WHERE kind = 'init' AND checksum_format = ?)
