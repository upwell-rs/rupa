//! What dropping something with `CASCADE` reaches.

use super::{assert_unreadable, fold, folded, refusal, table};
use crate::{Engine, Folder, Plan};
use rupa_core::schema::{ColumnDef, ColumnDefault, ColumnType, Table};

#[test]
fn a_column_goes_with_the_type_of_the_one_it_is_computed_from() {
    let schema = folded(
        "CREATE DOMAIN email AS text;
         CREATE TABLE u (id int, mail email,
             low text GENERATED ALWAYS AS (lower(mail)) STORED);
         DROP DOMAIN email CASCADE;",
    );

    assert_eq!(table(&schema, "u").columns.len(), 1);
}

#[test]
fn a_column_another_is_computed_from_goes_with_cascade_alone() {
    let known = "CREATE TABLE t (a int, b int GENERATED ALWAYS AS (a * 2) STORED)";
    let refused = refusal(&[known, "ALTER TABLE t DROP COLUMN a"]);
    let schema = fold(&[known, "ALTER TABLE t DROP b, DROP a"]).expect("the script folds");

    assert_eq!(
        refused.to_string(),
        "2, line 1 (`ALTER TABLE t DROP COLUMN a`): \
         column `a` of table `t` is still used by column `b` of table `t`"
    );
    assert_eq!(table(&schema, "t").columns, []);
    assert!(fold(&[known, "ALTER TABLE t DROP a CASCADE"]).is_ok());
}

#[test]
fn what_names_something_that_goes_cant_be_followed() {
    for script in [
        "CREATE TABLE t (n int, CONSTRAINT c CHECK (valid(n))); DROP FUNCTION valid(int) CASCADE",
        "CREATE DOMAIN d AS int DEFAULT f(); CREATE TABLE t (n d); DROP FUNCTION f() CASCADE",
        "CREATE SEQUENCE s; CREATE TABLE t (n int DEFAULT nextval('public.s'));
         ALTER SEQUENCE s RENAME TO z; DROP SEQUENCE z CASCADE",
        "CREATE TABLE t (n serial); ALTER TABLE t_n_seq RENAME TO z; DROP SEQUENCE z CASCADE",
        "CREATE TABLE t (n int DEFAULT f()); ALTER FUNCTION f() RENAME TO g;
         ALTER FUNCTION g() RENAME TO h; DROP FUNCTION h() CASCADE",
        "CREATE TABLE t (n int DEFAULT f()); ALTER FUNCTION f() SET SCHEMA app;
         DROP SCHEMA app CASCADE",
        "CREATE TABLE t (n int DEFAULT app.f()); DROP SCHEMA app CASCADE",
        "CREATE TABLE t (n int DEFAULT nextval('app.s')); DROP SCHEMA app CASCADE",
        "CREATE TABLE t (id int, n ext.citext); DROP SCHEMA ext CASCADE",
        "CREATE TABLE app.t (id int DEFAULT f()); DROP SCHEMA public CASCADE",
        "CREATE DOMAIN email AS text; CREATE TABLE t (n text DEFAULT 'a'::email);
         DROP DOMAIN email CASCADE",
        "CREATE TABLE a (id serial); CREATE TABLE b (n int DEFAULT nextval('a_id_seq'));
         DROP TABLE a CASCADE",
        "CREATE TABLE a (id serial); CREATE TABLE b (n int DEFAULT nextval('a_id_seq'));
         ALTER TABLE a DROP id CASCADE",
    ] {
        assert_unreadable(&[script]);
    }
}

#[test]
fn what_calls_a_function_that_goes_cant_be_followed() {
    let function = "RETURNS int IMMUTABLE LANGUAGE sql AS 'SELECT 1'";
    let calls = "CREATE TABLE t (a int DEFAULT f('x'))";

    for script in [
        format!(
            "CREATE TYPE mood AS ENUM ('x'); CREATE FUNCTION f(mood) {function}; {calls};
            DROP TYPE mood CASCADE"
        ),
        format!(
            "CREATE DOMAIN mood AS text; CREATE FUNCTION f(a public.mood[]) {function};
            {calls}; DROP DOMAIN mood CASCADE"
        ),
        format!(
            "CREATE TYPE mood AS ENUM ('x'); CREATE DOMAIN d AS mood;
            CREATE FUNCTION f(d) {function}; {calls}; DROP TYPE mood CASCADE"
        ),
        format!(
            "CREATE TYPE mood AS ENUM ('x'); CREATE FUNCTION f(mood) {function};
            ALTER TYPE mood RENAME TO state; ALTER FUNCTION f(state) RENAME TO g;
            CREATE TABLE t (a int DEFAULT g('x')); DROP TYPE state CASCADE"
        ),
        format!(
            "CREATE TYPE mood AS ENUM ('x'); CREATE FUNCTION g(mood) {function};
            CREATE OR REPLACE FUNCTION f(a text, b int DEFAULT g('x')) {function}; {calls};
            DROP TYPE mood CASCADE"
        ),
        format!(
            "CREATE TYPE mood AS ENUM ('x'); CREATE TABLE s (m mood);
            CREATE FUNCTION f(s.m%TYPE) {function}; {calls}; DROP TYPE mood CASCADE"
        ),
        format!(
            "CREATE TABLE r (a int); CREATE FUNCTION f(r) {function};
            CREATE TABLE t (a int, b int GENERATED ALWAYS AS (f(NULL)) STORED);
            DROP TABLE r CASCADE"
        ),
        format!(
            "CREATE TABLE r (a int); CREATE FUNCTION f(r) {function};
            ALTER TABLE r RENAME TO q; {calls}; DROP TABLE q CASCADE"
        ),
        "CREATE TABLE r (a int); CREATE FUNCTION f() RETURNS SETOF r
            LANGUAGE sql AS 'SELECT 1'; CREATE TABLE t (a int CHECK (f() IS NULL));
            DROP TABLE r CASCADE"
            .to_owned(),
        format!(
            "CREATE VIEW v AS SELECT 1; CREATE FUNCTION f(v) {function}; {calls};
            DROP VIEW v CASCADE"
        ),
        format!(
            "CREATE TABLE r (a int); CREATE VIEW v AS SELECT a FROM r;
            CREATE FUNCTION f(v) {function}; {calls}; ALTER TABLE r DROP a CASCADE"
        ),
        format!(
            "CREATE TABLE r (a int);
            CREATE FUNCTION f(text) RETURNS int RETURN (SELECT max(a) FROM r); {calls};
            ALTER TABLE r DROP a CASCADE"
        ),
        format!(
            "CREATE SCHEMA app; CREATE FUNCTION f(app.mood) {function}; {calls};
            DROP SCHEMA app CASCADE"
        ),
        format!(
            "CREATE FUNCTION g() {function}; CREATE FUNCTION f(a text, b int DEFAULT g())
            {function}; {calls}; DROP FUNCTION g() CASCADE"
        ),
        format!(
            "CREATE SEQUENCE s; CREATE FUNCTION f(a text, b bigint DEFAULT nextval('\"public\".S'))
            {function}; {calls}; DROP SEQUENCE s CASCADE"
        ),
        "CREATE SEQUENCE \"S\"; CREATE FUNCTION f() RETURNS bigint RETURN nextval('\"S\"');
            CREATE TABLE t (a bigint DEFAULT f()); DROP SEQUENCE \"S\" CASCADE"
            .to_owned(),
    ] {
        assert_unreadable(&[&script]);
    }
}

#[test]
fn what_is_of_the_row_type_of_a_table_that_goes_cant_be_followed() {
    for column in [
        "b r",
        "b r[]",
        "b text DEFAULT (ROW(1)::r)::text",
        "b oid DEFAULT 'r'::regclass",
    ] {
        let script = format!("CREATE TABLE r (a int); CREATE TABLE t (a int, {column})");
        assert_unreadable(&[&script, "DROP TABLE r CASCADE"]);
    }
}

#[test]
fn a_function_that_isnt_called_or_stays_is_no_obstacle() {
    let schema = folded(
        "CREATE TYPE mood AS ENUM ('x');
         CREATE TABLE r (a int, m mood);
         CREATE FUNCTION f(mood, r) RETURNS int LANGUAGE sql AS 'SELECT 1';
         CREATE FUNCTION touch(a int, b int DEFAULT 5 % 2) RETURNS int IMMUTABLE LANGUAGE sql
             AS 'SELECT mood FROM r';
         CREATE TABLE t (id serial, n int DEFAULT touch(1), at timestamptz DEFAULT now(),
             kind text DEFAULT 'r', low text GENERATED ALWAYS AS (lower('mood')) STORED,
             CHECK (length(kind) > 0));
         CREATE VIEW v AS SELECT a FROM r;
         DROP TABLE r CASCADE;
         CREATE VIEW v AS SELECT 1 AS a;
         DROP VIEW v CASCADE;
         CREATE TYPE other AS (a int);
         DROP TYPE other CASCADE;
         CREATE SEQUENCE s;
         CREATE FUNCTION body() RETURNS bigint AS 'SELECT nextval(''s'')' LANGUAGE sql;
         ALTER TABLE t ALTER n SET DEFAULT body();
         DROP SEQUENCE s CASCADE;",
    );

    assert_eq!(table(&schema, "t").columns.len(), 5);
}

#[test]
fn a_column_or_a_word_in_a_string_isnt_what_goes() {
    folded(
        "CREATE DOMAIN email AS text;
         CREATE TABLE t (id serial, email email, touch text DEFAULT 'to touch',
             other text CHECK (lower(touch) <> ''));
         CREATE INDEX ON t (lower(touch));
         DROP FUNCTION touch() CASCADE;
         DROP FUNCTION app.touch(int) CASCADE;
         DROP SCHEMA touch CASCADE;
         DROP DOMAIN email CASCADE;
         DROP TABLE t CASCADE;
         CREATE TABLE a (id serial);
         CREATE TABLE b (n int DEFAULT nextval('a_id_seq'));
         DROP TABLE a, b CASCADE;",
    );
}

#[test]
fn the_expression_of_a_planned_default_is_searched() {
    for (text, reached) in [("f()", true), ("g()", false)] {
        let mut folder = Folder::new(Engine::Postgres);
        let column = ColumnDef::new("n", ColumnType::Int).default(ColumnDefault::Sql(text));
        let table = Table::named("t").column(column);

        folder
            .plan("1", &Plan::new().create_table(table))
            .expect("the table folds");

        let dropped = folder.script("2", 1, "DROP FUNCTION f() CASCADE");

        assert_eq!(dropped.is_err(), reached, "{text}: {dropped:?}");
    }
}

#[test]
fn fields_are_dropped_before_others_are_added() {
    let schema = folded(
        "CREATE TYPE c AS (a int, b int);
         ALTER TYPE c ADD ATTRIBUTE a text, DROP ATTRIBUTE a;",
    );

    assert_eq!(schema.types.len(), 1);
}
