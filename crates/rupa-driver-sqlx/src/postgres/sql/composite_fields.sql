-- The composite type $1 names, or else the one of the oid $2, with its fields
-- in their order: the type's oid, then each field's name, type, and the type it
-- stores and that type's kind, a domain being over its base type. One row
-- without a field for a type of none, and no rows when there is no such
-- composite type.
SELECT
    t.oid::pg_catalog.int8,
    a.attname::pg_catalog.text,
    a.atttypid::pg_catalog.int8,
    b.oid::pg_catalog.int8,
    b.typtype::pg_catalog.text
FROM pg_catalog.pg_type t
LEFT JOIN pg_catalog.pg_attribute a
    ON a.attrelid OPERATOR(pg_catalog.=) t.typrelid
    AND a.attnum OPERATOR(pg_catalog.>) 0
    AND NOT a.attisdropped
LEFT JOIN pg_catalog.pg_type f
    ON f.oid OPERATOR(pg_catalog.=) a.atttypid
LEFT JOIN pg_catalog.pg_type b
    ON b.oid OPERATOR(pg_catalog.=) CASE
        WHEN f.typtype OPERATOR(pg_catalog.=) 'd' THEN f.typbasetype
        ELSE f.oid
    END
WHERE t.oid OPERATOR(pg_catalog.=) COALESCE(
        pg_catalog.to_regtype($1)::pg_catalog.oid,
        $2::pg_catalog.oid
    )
    AND t.typtype OPERATOR(pg_catalog.=) 'c'
ORDER BY a.attnum
