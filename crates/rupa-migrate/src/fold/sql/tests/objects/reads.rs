//! Which columns a query reads, seen by whether its view goes with one.

use super::super::check::{check_on, scripts};
use super::super::{assert_unreadable, folded};
use super::objects;
use crate::Engine::Postgres;

/// Makes tables whose columns have some names in common.
const MADE: &str = "CREATE TYPE addr AS (city text, zip text);
    CREATE TABLE t (a int, b int, c int, addr addr);
    CREATE TABLE u (a int, b int, d int);
    CREATE TABLE w (c int, e int);
    CREATE FUNCTION rows_of() RETURNS SETOF t LANGUAGE sql AS 'SELECT * FROM t';
    CREATE FUNCTION f() RETURNS trigger LANGUAGE plpgsql AS 'BEGIN RETURN NEW; END';
    CREATE FUNCTION g(b int) RETURNS int LANGUAGE sql AS 'SELECT 1'";

const DROPPED: &str = "ALTER TABLE t DROP COLUMN b CASCADE";

const DROPPED_OTHER: &str = "ALTER TABLE w DROP COLUMN e CASCADE";

/// Whether the object `made` goes with the column `b` of the table `t`.
fn goes(made: &'static str) -> bool {
    let before = objects(Postgres, &[MADE, made]);
    let after = objects(Postgres, &[MADE, made, DROPPED]);

    let goes = before != after;
    let again = if goes { made } else { DROPPED_OTHER };

    if let Err(refused) = check_on(Postgres, &scripts(&[MADE, made, DROPPED, again])) {
        panic!("{made}: {refused}");
    }

    goes
}

#[test]
fn a_view_that_reads_a_column_goes_with_it() {
    let wrong = [
        "SELECT DISTINCT ON (a) * FROM t",
        "TABLE t",
        "SELECT a, b AS k, d, NULL::addr AS e FROM u UNION TABLE t",
        "SELECT t.a FROM t NATURAL JOIN u",
        "SELECT a FROM t JOIN u USING (a, b)",
        "SELECT q FROM t AS x (p, q)",
        "SELECT x.q FROM t x (p, q)",
        "SELECT x.* FROM t x (p, q)",
        "SELECT a FROM t GROUP BY a, b",
        "SELECT a AS b FROM t ORDER BY abs(b)",
        "SELECT (t).b FROM t",
        "SELECT (t.*).b FROM t",
        "SELECT (t).* FROM t",
        "SELECT x.c FROM t x JOIN w ON w.c = x.b",
        "SELECT 1 AS a FROM u WHERE EXISTS (SELECT * FROM t)",
        "SELECT e FROM w WHERE EXISTS (SELECT 1 FROM t WHERE b = e)",
        "SELECT (SELECT max(w.c) FROM w WHERE w.c = b) FROM t",
        "SELECT x.k FROM (SELECT b AS k FROM t) x",
        "SELECT y.e FROM t, LATERAL (SELECT e FROM w WHERE c = b) y",
        "WITH x AS (SELECT b FROM t) SELECT 1 AS a FROM x",
        "SELECT rank() OVER (ORDER BY b) FROM t",
        "SELECT a AS b FROM t WHERE b > 1",
        "SELECT public.t.b FROM public.t",
    ]
    .into_iter()
    .filter(|query| !goes(view(query)));

    assert_eq!(wrong.collect::<Vec<_>>(), Vec::<&str>::new());
}

#[test]
fn a_view_that_only_seems_to_name_a_column_stays() {
    let wrong = [
        "SELECT a AS b FROM t ORDER BY b",
        "SELECT a b FROM t ORDER BY b DESC, a",
        "SELECT a AS b FROM t UNION SELECT a FROM u ORDER BY b",
        "SELECT (addr).city AS b, a FROM t",
        "SELECT x.b, t.a FROM t, json_to_recordset('[]') AS x (b int)",
        "SELECT g(b => a) FROM t",
        "SELECT g(b := a) FROM t",
        "SELECT p FROM t AS x (p, q)",
        "SELECT t.a AS k, u.* FROM t, u",
        "SELECT u.b FROM t, u",
        "SELECT t.a FROM t NATURAL JOIN w",
        "SELECT * FROM (SELECT a FROM t) x",
        "SELECT x.b FROM (SELECT a AS b FROM t) x",
        "SELECT count(t.*) FROM t",
        "SELECT to_json(t) FROM t",
        "SELECT t FROM t",
        "SELECT sum(a) OVER b FROM t WINDOW b AS (PARTITION BY c)",
        "SELECT t.a FROM t WHERE EXISTS (SELECT b FROM u)",
        "SELECT x.b FROM u x, t",
    ]
    .into_iter()
    .filter(|query| goes(view(query)));

    assert_eq!(wrong.collect::<Vec<_>>(), Vec::<&str>::new());
}

#[test]
fn a_body_reads_the_columns_it_names() {
    for (body, expected) in [
        ("(SELECT max(b) FROM t)", true),
        ("(SELECT max(a) FROM t)", false),
        ("(SELECT count(*) FROM u WHERE b = 1)", false),
    ] {
        let made = format!("CREATE FUNCTION body() RETURNS bigint LANGUAGE sql RETURN {body}");

        assert_eq!(goes(made.leak()), expected, "{body}");
    }
}

#[test]
fn a_view_that_may_read_a_column_cant_be_followed() {
    for query in [
        "SELECT x.b FROM rows_of() x",
        "SELECT * FROM rows_of()",
        "SELECT (rows_of()).b",
        "SELECT ('(1,2,3,)'::t).b",
    ] {
        assert_unreadable(&[MADE, view(query), DROPPED]);
    }
}

#[test]
fn a_trigger_reads_the_columns_it_compares() {
    let of = |when: &str| {
        format!(
            "CREATE TRIGGER x BEFORE UPDATE ON t FOR EACH ROW WHEN ({when}) EXECUTE FUNCTION f()"
        )
        .leak()
    };

    assert!(goes(of("NEW.b > OLD.a")));
    assert!(goes(of("old.b IS NULL")));
    assert!(!goes(of("NEW.a > OLD.c")));
}

#[test]
fn a_renamed_column_is_followed_in_its_own_table() {
    const VIEW: &str = "CREATE VIEW v AS SELECT t.b, u.b AS other FROM t, u";

    for (renamed, dropped, left) in [
        ("t RENAME COLUMN b TO k", "u DROP COLUMN b", false),
        ("t RENAME COLUMN b TO k", "t DROP COLUMN k", false),
        ("u RENAME COLUMN b TO k", "t DROP COLUMN c", true),
        ("u RENAME COLUMN d TO k", "u DROP COLUMN k", true),
        ("t RENAME TO moved", "moved DROP COLUMN b", false),
    ] {
        let script =
            format!("{MADE}; {VIEW}; ALTER TABLE {renamed}; ALTER TABLE {dropped} CASCADE");
        let schema = folded(&script);
        let found = schema.objects.iter().any(|own| own.name == "v");

        assert_eq!(found, left, "{renamed}; {dropped}");
    }
}

#[test]
fn a_view_grouped_by_a_key_stays_without_a_foreign_key() {
    const KEYED: &str = "CREATE TABLE p (id int PRIMARY KEY, name text);
        CREATE TABLE c (id int PRIMARY KEY, p int, CONSTRAINT c_p FOREIGN KEY (p) REFERENCES p);
        CREATE VIEW v AS SELECT id, p FROM c GROUP BY id";

    let left = objects(
        Postgres,
        &[KEYED, "ALTER TABLE c DROP CONSTRAINT c_p CASCADE"],
    );

    assert_eq!(left, ["view `v`"]);
    assert_unreadable(&[KEYED, "ALTER TABLE c DROP CONSTRAINT c_pkey CASCADE"]);
}

/// The statement that makes the view `v` of `query`.
fn view(query: &str) -> &'static str {
    format!("CREATE VIEW v AS {query}").leak()
}
