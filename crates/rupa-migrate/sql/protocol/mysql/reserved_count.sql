SELECT COUNT(*)
FROM information_schema.tables
WHERE table_schema = DATABASE() AND LEFT(LOWER(table_name), 6) = '_rupa_'
