//! What each kind of statement is read as.

use super::folded;
use crate::Engine;
use crate::fold::sql::change::{Called, Change};
use crate::fold::sql::{Extent, Script};

/// What becomes of a statement.
#[derive(Debug, PartialEq, Eq)]
enum Reading {
    Applied,
    Skipped,
    /// Skipped, though a check is uncertain from there on.
    Calls,
    /// Something with a name that is neither a table nor a type is made.
    Created,
    /// Such a thing goes.
    Dropped,
    /// Such a thing gets another name or schema.
    Renamed,
    /// Such a thing has to be there.
    Altered,
    Unreadable,
    SearchPath,
}

/// What `sql`, one statement, is read as.
fn reading(sql: &str) -> Reading {
    let Script(statements) = Script::read(Engine::Postgres, sql, Extent::Part)
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
    let [statement] = statements.as_slice() else {
        panic!("{sql} is one statement");
    };

    match statement.change.as_ref().expect("the statement splits") {
        Change::Nothing | Change::CreateResting(_) => Reading::Skipped,
        Change::Query(Called::BuiltIn(_)) | Change::Data(Called::BuiltIn(_)) => Reading::Skipped,
        Change::Data(Called::Unknown) => Reading::Calls,
        Change::Query(Called::Unknown) | Change::Unreadable => Reading::Unreadable,
        Change::SearchPath => Reading::SearchPath,
        Change::CreateObject(_) => Reading::Created,
        Change::DropObjects(_) => Reading::Dropped,
        Change::RenameObject(_) => Reading::Renamed,
        Change::AlterObject(_) => Reading::Altered,
        Change::CreateTable(_)
        | Change::CopyTable(_)
        | Change::Table(_)
        | Change::RenameTables(_)
        | Change::DropTables(_)
        | Change::AlterTable(_)
        | Change::CreateIndex(_)
        | Change::DropIndexes(_)
        | Change::RenameIndex(_)
        | Change::CreateType(_)
        | Change::AlterType { .. }
        | Change::DropTypes(_)
        | Change::Comment { .. } => Reading::Applied,
    }
}

fn assert_read(expected: &Reading, statements: &[&str]) {
    for sql in statements {
        assert_eq!(reading(sql), *expected, "{sql}");
    }
}

#[test]
fn what_changes_tables_and_types_is_applied() {
    assert_read(
        &Reading::Applied,
        &[
            "CREATE TABLE t (id int)",
            "create unlogged table if not exists app.t (id int)",
            "ALTER TABLE t ADD c int",
            "DROP TABLE IF EXISTS t, u CASCADE",
            "ALTER TABLE t RENAME TO u",
            "ALTER TABLE t SET SCHEMA app",
            "CREATE UNIQUE INDEX CONCURRENTLY i ON t (c)",
            "ALTER INDEX i RENAME TO j",
            "DROP INDEX CONCURRENTLY IF EXISTS i",
            "CREATE TYPE mood AS ENUM ('a')",
            "CREATE TYPE pair AS (a int, b text)",
            "CREATE TYPE span AS RANGE (subtype = int)",
            "CREATE DOMAIN email AS text NOT NULL",
            "ALTER TYPE mood ADD VALUE 'b' BEFORE 'a'",
            "ALTER TYPE pair ADD ATTRIBUTE c int CASCADE",
            "ALTER TYPE mood SET SCHEMA app",
            "ALTER DOMAIN email DROP NOT NULL",
            "DROP TYPE mood, pair CASCADE",
            "DROP DOMAIN email",
            "COMMENT ON TABLE t IS 'x'",
            "COMMENT ON COLUMN app.t.c IS NULL",
            "COMMENT ON DOMAIN email IS 'x'",
        ],
    );
}

#[test]
fn what_has_a_name_beside_tables_and_types_is_told_apart() {
    assert_read(
        &Reading::Created,
        &[
            "CREATE SCHEMA app",
            "CREATE SCHEMA IF NOT EXISTS app AUTHORIZATION someone",
            "CREATE FUNCTION f() RETURNS int LANGUAGE sql AS $$ DROP TABLE t; $$",
            "CREATE FUNCTION f() RETURNS int LANGUAGE sql SET search_path = app AS 'SELECT 1'",
            "CREATE OR REPLACE FUNCTION app.f(a mood) RETURNS TABLE (b int) RETURN 1",
            "CREATE OR REPLACE PROCEDURE p() LANGUAGE sql AS $x$ DROP TABLE t; $x$",
            "CREATE AGGREGATE total(int) (SFUNC = int4pl, STYPE = int)",
            "CREATE TRIGGER g BEFORE UPDATE ON t FOR EACH ROW EXECUTE FUNCTION f()",
            "CREATE CONSTRAINT TRIGGER g AFTER UPDATE ON t FOR EACH ROW EXECUTE FUNCTION f()",
            "CREATE EXTENSION IF NOT EXISTS citext",
            "CREATE OR REPLACE VIEW v AS SELECT 1",
            "CREATE MATERIALIZED VIEW v AS SELECT 1",
            "CREATE SEQUENCE s",
            "CREATE TEMP VIEW v AS SELECT 1",
            "CREATE TEMP TABLE t AS SELECT 1",
            "SELECT 1 AS one INTO TEMP t",
        ],
    );
    assert_read(
        &Reading::Dropped,
        &[
            "DROP SCHEMA app",
            "DROP SCHEMA app CASCADE",
            "DROP FUNCTION f(int) CASCADE",
            "DROP PROCEDURE p()",
            "DROP ROUTINE IF EXISTS r",
            "DROP AGGREGATE total(int), rest(*)",
            "DROP TRIGGER g ON t CASCADE",
            "DROP EXTENSION citext",
            "DROP MATERIALIZED VIEW v",
            "DROP SEQUENCE s CASCADE",
        ],
    );
    assert_read(
        &Reading::Renamed,
        &[
            "ALTER SCHEMA app RENAME TO old",
            "ALTER PROCEDURE p() RENAME TO q",
            "ALTER FUNCTION f(int) SET SCHEMA app",
            "ALTER TRIGGER g ON t RENAME TO h",
            "ALTER VIEW v RENAME TO w",
            "ALTER SEQUENCE s SET SCHEMA app",
        ],
    );
    assert_read(
        &Reading::Altered,
        &[
            "ALTER PROCEDURE p() OWNER TO someone",
            "ALTER FUNCTION f(int) DEPENDS ON EXTENSION citext",
            "ALTER SEQUENCE s OWNED BY t.a",
            "ALTER EXTENSION citext UPDATE",
        ],
    );
}

#[test]
fn what_a_schema_doesnt_hold_is_skipped() {
    assert_read(
        &Reading::Skipped,
        &[
            "WITH old AS (SELECT 1) INSERT INTO t (a, b) VALUES (now(), (1)) \
             ON CONFLICT (a) DO UPDATE SET (a, b) = (SELECT max(a), 2 FROM t)",
            "EXPLAIN SELECT count(*) FROM t",
            "EXPLAIN SELECT drop_table('u')",
            "EXPLAIN (ANALYZE false, VERBOSE) CREATE TABLE made AS SELECT 1 AS a",
            "EXPLAIN ANALYZE SELECT count(*) FROM t",
            "WITH RECURSIVE x (n) AS (SELECT 1), y (n) AS MATERIALIZED (SELECT 2) \
             SELECT CASE WHEN (n > 1) THEN (n) END, n::numeric(3, 1) FROM x WHERE n IN (1)",
            "WITH x AS (DELETE FROM t RETURNING id) SELECT count(*) FROM x",
            "SELECT pg_catalog.lower('x'), cast(1 AS numeric(3, 1))",
            "VALUES (now()), (NULL)",
            "COPY t (a, b) TO '/dev/null'",
            "COPY (SELECT a FROM t) TO '/dev/null'",
            "DECLARE c CURSOR WITH HOLD FOR SELECT 1",
            "DROP LANGUAGE l",
            "INSERT INTO t VALUES ('CREATE TABLE u (id int)')",
            "WITH old AS (SELECT 1) UPDATE t SET c = 1",
            "DELETE FROM t",
            "MERGE INTO t USING u ON t.id = u.id WHEN MATCHED THEN DELETE",
            "TRUNCATE t",
            "SELECT 1",
            "SELECT setval('t_id_seq', (SELECT max(id) FROM t))",
            "GRANT SELECT ON t TO PUBLIC",
            "REVOKE ALL ON t FROM PUBLIC",
            "CREATE POLICY p ON t USING (true)",
            "ALTER POLICY p ON t RENAME TO q",
            "ALTER TYPE pair OWNER TO someone",
            "COMMENT ON FUNCTION f() IS 'x'",
            "COMMENT ON VIEW v IS 'x'",
            "REFRESH MATERIALIZED VIEW v",
            "ANALYZE t",
            "LOCK TABLE t",
            "SET LOCAL lock_timeout = '1s'",
            "ALTER DEFAULT PRIVILEGES GRANT SELECT ON TABLES TO PUBLIC",
        ],
    );
    assert_read(
        &Reading::Calls,
        &[
            "INSERT INTO t SELECT drop_table('u')",
            "WITH gone AS (SELECT drop_table('u')) DELETE FROM t",
            "UPDATE t SET slug = app.slugify(title)",
            "EXPLAIN ANALYZE INSERT INTO t SELECT drop_table('u')",
        ],
    );
}

#[test]
fn what_may_change_anything_is_unreadable() {
    assert_read(
        &Reading::Unreadable,
        &[
            "DO $$ BEGIN NULL; END $$",
            "CALL p()",
            "CREATE TABLE t AS SELECT 1",
            "CREATE TABLE t (LIKE u)",
            "CREATE TABLE t (id int) INHERITS (u)",
            "CREATE TABLE t PARTITION OF u DEFAULT",
            "CREATE TABLE t OF pair",
            "SELECT 1 AS one INTO t",
            "SELECT add_column('t')",
            "SELECT app.setup()",
            "SELECT app.format('x')",
            "SELECT \"Lower\"('x')",
            "WITH x AS (SELECT drop_table('u')) SELECT * FROM x",
            "WITH x AS (UPDATE pg_attribute SET attnotnull = false RETURNING 1) SELECT 1",
            "WITH x AS (DELETE FROM ONLY pg_catalog.pg_class) INSERT INTO t VALUES (1)",
            "VALUES (drop_table('u'))",
            "DECLARE c CURSOR FOR SELECT drop_table('u')",
            "COPY (SELECT drop_table('u')) TO '/dev/null'",
            "EXPLAIN ANALYZE SELECT drop_table('u')",
            "EXPLAIN ANALYZE VERBOSE CREATE TABLE made AS SELECT 1 AS a",
            "EXPLAIN (VERBOSE, ANALYZE) SELECT drop_table('u')",
            "EXPLAIN (ANALYZE on) UPDATE pg_attribute SET attnotnull = false",
            "DROP ACCESS METHOD m CASCADE",
            "DROP LANGUAGE l CASCADE",
            "DROP PROCEDURAL LANGUAGE l CASCADE",
            "DROP TRANSFORM FOR int LANGUAGE l CASCADE",
            "UPDATE pg_attribute SET attnotnull = false",
            "ALTER TABLE t INHERIT u",
            "ALTER TABLE t ATTACH PARTITION u DEFAULT",
            "ALTER TABLE t FROBNICATE",
            "CREATE FOREIGN TABLE t (id int) SERVER s",
            "IMPORT FOREIGN SCHEMA s FROM SERVER s INTO app",
            "DROP OWNED BY someone",
            "DROP EXTENSION citext CASCADE",
            "ALTER EXTENSION citext ADD TABLE t",
            "CREATE SCHEMA app CREATE TABLE t (id int)",
            "FROBNICATE t",
        ],
    );
    assert_read(
        &Reading::SearchPath,
        &[
            "SET LOCAL search_path = app",
            "DO $$ BEGIN SET LOCAL search_path = app; END $$",
            "SET LOCAL ROLE someone",
            "SET LOCAL SCHEMA 'app'",
        ],
    );
}

#[test]
fn clauses_sqlparser_refuses_are_applied() {
    let schema = folded(
        "CREATE SCHEMA app;
         CREATE TABLE t (id int, email text);
         CREATE INDEX t_id ON t (id);
         DROP INDEX CONCURRENTLY t_id;
         ALTER TABLE t SET SCHEMA app;
         CREATE TYPE pair AS (a int, b text);
         ALTER TYPE pair DROP ATTRIBUTE b, ALTER ATTRIBUTE a TYPE bigint, ADD ATTRIBUTE c date;
         ALTER TYPE pair SET SCHEMA app;
         CREATE DOMAIN mail AS text DEFAULT 'none';
         ALTER DOMAIN mail SET NOT NULL;
         ALTER DOMAIN mail DROP DEFAULT;
         CREATE PROCEDURE p() LANGUAGE sql AS $$ DROP TABLE t; $$;
         CREATE SEQUENCE s;
         ALTER SEQUENCE s RESTART WITH 5;",
    );
    let types: Vec<_> = schema
        .types
        .iter()
        .map(|ty| (ty.schema.as_deref(), ty.name.as_str()))
        .collect();

    assert_eq!(types, [(None, "mail"), (Some("app"), "pair")]);
    assert_eq!(schema.tables.len(), 1, "{schema:?}");
    assert_eq!(schema.tables[0].schema.as_deref(), Some("app"));
    assert_eq!(schema.tables[0].indexes, []);
}
