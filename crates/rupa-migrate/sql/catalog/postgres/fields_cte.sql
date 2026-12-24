owners AS (
    SELECT false AS of_type, oid, schema, name FROM tables
    UNION ALL
    SELECT true, typrelid, schema, name FROM types WHERE kind = 'c'
), ancestry AS (
    SELECT d.oid, d.typbasetype AS base, d.typnotnull AS required
    FROM pg_catalog.pg_type d
    WHERE d.typtype = 'd'
    UNION ALL
    SELECT a.oid, d.typbasetype, d.typnotnull
    FROM ancestry a
    JOIN pg_catalog.pg_type d ON d.oid = a.base AND d.typtype = 'd'
), domains AS (
    SELECT d.oid, a.required,
           CASE WHEN d.typdefault !~ '^NULL(::|$)' THEN 'default' END AS supplied
    FROM (SELECT oid, pg_catalog.bool_or(required) AS required FROM ancestry GROUP BY oid) a
    JOIN pg_catalog.pg_type d ON d.oid = a.oid
), fields AS (
    SELECT o.of_type, o.schema, o.name AS owner, a.attname::text AS name,
           a.attnum AS position, a.atttypid AS type, a.atttypmod AS modifier,
           d.required IS NOT TRUE AND (NOT a.attnotnull OR EXISTS (
               SELECT FROM pg_catalog.pg_constraint k
               WHERE k.conrelid = o.oid AND k.contype = 'n' AND NOT k.convalidated
                 AND k.conkey OPERATOR(pg_catalog.=) ARRAY[a.attnum]
           )) AS nullable,
           CASE
               WHEN a.attidentity <> '' THEN 'identity'
               WHEN a.attgenerated <> '' THEN 'computed'
               WHEN pg_catalog.pg_get_expr(v.adbin, v.adrelid) ~ '^NULL(::|$)' THEN NULL
               WHEN v.oid IS NOT NULL THEN 'default'
               WHEN NOT o.of_type THEN d.supplied
           END AS supplied,
           pg_catalog.col_description(o.oid, a.attnum) AS comment
    FROM owners o
    JOIN pg_catalog.pg_attribute a
      ON a.attrelid = o.oid AND a.attnum > 0 AND NOT a.attisdropped
    LEFT JOIN pg_catalog.pg_attrdef v ON v.adrelid = o.oid AND v.adnum = a.attnum
    LEFT JOIN domains d ON d.oid = a.atttypid
    UNION ALL
    SELECT true, t.schema, t.name, t.name, 1, b.typbasetype, b.typtypmod, NOT b.typnotnull,
           d.supplied, NULL
    FROM types t
    JOIN pg_catalog.pg_type b ON b.oid = t.oid
    JOIN domains d ON d.oid = t.oid
    WHERE t.kind = 'd'
)
