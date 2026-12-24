members AS (
    SELECT d.classid, d.objid
    FROM pg_catalog.pg_depend d
    WHERE d.objsubid = 0 AND (d.deptype = 'e' OR (d.deptype = 'i'
      AND d.classid = 'pg_catalog.pg_proc'::pg_catalog.regclass::pg_catalog.oid))
)
