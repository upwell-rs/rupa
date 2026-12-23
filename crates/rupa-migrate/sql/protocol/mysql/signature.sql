SELECT COALESCE(GROUP_CONCAT(
    CONCAT(LOWER(column_name), ' ', LOWER(column_type), IF(is_nullable = 'NO', ' not null', ''))
    ORDER BY ordinal_position SEPARATOR ', '
), '')
FROM information_schema.columns
WHERE table_schema = DATABASE() AND table_name = ?
