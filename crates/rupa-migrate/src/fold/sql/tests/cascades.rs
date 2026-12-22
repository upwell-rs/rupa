//! What dropping something with `CASCADE` reaches.

use super::{fold, folded, refusal, table};
use crate::{Engine, FoldErrorKind, Folder, Plan};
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
        let refused = refusal(&[script]);

        assert!(
            matches!(*refused.kind, FoldErrorKind::Unreadable),
            "{script}: {refused:?}"
        );
    }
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
