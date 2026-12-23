//! Which columns a query reads, seen by whether its view goes with one.

use super::super::{assert_unreadable, folded};
use super::{assert_passes, objects};
use crate::Engine::Postgres;

/// Makes tables whose columns have some names in common.
pub(super) const MADE: &str = "CREATE TYPE addr AS (city text, zip text);
    CREATE TABLE t (a int, b int, c int, addr addr);
    CREATE TABLE u (a int, b int, d int);
    CREATE TABLE w (c int, e int);
    CREATE FUNCTION rows_of() RETURNS SETOF t LANGUAGE sql AS 'SELECT * FROM t';
    CREATE FUNCTION f() RETURNS trigger LANGUAGE plpgsql AS 'BEGIN RETURN NEW; END';
    CREATE FUNCTION g(b int) RETURNS int LANGUAGE sql AS 'SELECT 1'";

pub(super) const DROPPED: &str = "ALTER TABLE t DROP COLUMN b CASCADE";

const DROPPED_OTHER: &str = "ALTER TABLE w DROP COLUMN e CASCADE";

/// The same tables, of whose columns a check knows none.
const UNKNOWN: &str = "CREATE TYPE addr AS (city text, zip text);
    CREATE TABLE IF NOT EXISTS t ();
    CREATE TABLE IF NOT EXISTS u ();
    CREATE TABLE IF NOT EXISTS w ();
    CREATE FUNCTION f() RETURNS trigger LANGUAGE plpgsql AS 'BEGIN RETURN NEW; END'";

/// Whether the object `made` goes with the column `b` of the table `t`. If it
/// does, a check lets it be made again, also without knowing the column.
pub(super) fn goes(made: &'static str) -> bool {
    let before = objects(Postgres, &[MADE, made]);
    let after = objects(Postgres, &[MADE, made, DROPPED]);

    let goes = before != after;
    let again = if goes { made } else { DROPPED_OTHER };

    for tables in [MADE, UNKNOWN] {
        assert_passes(Postgres, &[tables, made, DROPPED, again]);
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
        "SELECT c AS b, rank() OVER (ORDER BY b) AS r FROM t",
        "SELECT a AS b, sum(c) OVER win FROM t WINDOW win AS (ORDER BY b)",
        "SELECT a, array_agg(c ORDER BY b) AS b FROM t GROUP BY a",
        "SELECT a, c AS b FROM t ORDER BY (SELECT b)",
        "SELECT a AS b FROM t UNION (SELECT a AS k FROM t ORDER BY b)",
        "((SELECT a FROM t)) ORDER BY b",
        "SELECT min(a) AS b FROM t GROUP BY b",
        "SELECT DISTINCT ON (a, abs(b)) a, c AS b FROM t",
        "WITH t AS (SELECT a, b FROM t) SELECT a FROM t",
        "SELECT a FROM t WHERE b = 1 AND a IN (WITH t AS (SELECT 1 AS a) SELECT a FROM t)",
        "SELECT a FROM t WHERE a IN (WITH q AS (SELECT 1 AS k) SELECT b FROM q)",
        "WITH RECURSIVE r AS (SELECT a FROM u UNION ALL SELECT t.a FROM r JOIN t ON t.b = r.a) \
            SELECT a FROM r",
        "SELECT t.a FROM w JOIN t ON b = w.e JOIN u ON u.a = w.c",
        "SELECT x.a FROM (t JOIN w USING (c)) x WHERE x.b > 1",
        "SELECT a FROM u JOIN t USING (a, b) JOIN w ON w.c = t.c",
        "SELECT a BETWEEN 1 AND b AS k FROM t",
        "SELECT CASE a WHEN 1 THEN 2 ELSE b END AS k FROM t",
        "SELECT a OPERATOR(pg_catalog.+) b AS k FROM t",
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
        "SELECT u.b FROM t JOIN u ON t.a = u.a ORDER BY b",
        "SELECT u.b FROM t JOIN u ON t.a = u.a ORDER BY (b) DESC NULLS LAST",
        "SELECT x.* FROM t, (SELECT b FROM u) x ORDER BY b",
        "SELECT DISTINCT ON (b) a AS b FROM t",
        "SELECT DISTINCT ON (b) u.b FROM t, u",
        "SELECT a, array_agg(c ORDER BY c) AS b FROM t GROUP BY a ORDER BY b",
        "SELECT c AS b FROM w GROUP BY b",
        "(SELECT a AS b FROM t) UNION (SELECT a FROM u) ORDER BY b",
        "SELECT u.a FROM u JOIN u y USING (b) JOIN t ON t.a = u.a",
        "SELECT u.a FROM u JOIN w ON b = w.c JOIN t ON t.a = u.a",
        "WITH t AS (SELECT a, d AS b FROM u) SELECT b FROM t",
        "WITH x AS (SELECT a FROM t), y AS (SELECT a AS b FROM x) SELECT b FROM y",
        "WITH x (b) AS (SELECT a FROM t) SELECT b FROM x, w",
        "SELECT CASE a WHEN 1 THEN 2 END b FROM t",
        "SELECT a IS NULL b FROM t",
        "SELECT NULL b FROM t",
        "SELECT true b FROM t",
        "SELECT current_date b FROM t",
        "SELECT CURRENT_USER b FROM t",
        "SELECT localtimestamp b FROM t",
        "SELECT now()::timestamp with time zone b FROM t",
        "SELECT a::numeric(10, 2) b FROM t",
        "SELECT a IS DISTINCT FROM c b FROM t",
        "SELECT a, sum(c) OVER (b ORDER BY a) FROM t WINDOW b AS (PARTITION BY c)",
        "SELECT a FROM t b FOR UPDATE OF b",
    ]
    .into_iter()
    .filter(|query| goes(view(query)));

    assert_eq!(wrong.collect::<Vec<_>>(), Vec::<&str>::new());
}

#[test]
fn a_word_of_the_syntax_is_no_column() {
    const WORDS: &str = "CREATE TABLE z (id int, ts timestamp, partition int, current int,
        row int, nulls int, first int, year int, date date, ordinality int, count int,
        content text, pg_collation_for int)";

    for (column, query, left) in [
        (
            "partition",
            "rank() OVER (PARTITION BY id ORDER BY id)",
            true,
        ),
        ("partition", "rank() OVER (PARTITION BY partition)", false),
        (
            "current",
            "sum(id) OVER (ORDER BY id ROWS CURRENT ROW)",
            true,
        ),
        ("row", "sum(id) OVER (ORDER BY id ROWS CURRENT ROW)", true),
        ("row", "row", false),
        ("nulls", "id FROM z ORDER BY id DESC NULLS LAST", true),
        ("nulls", "id FROM z ORDER BY id, nulls", false),
        (
            "first",
            "id FROM z ORDER BY id FETCH FIRST 1 ROW ONLY",
            true,
        ),
        ("first", "id first", true),
        ("year", "extract(year FROM ts)", true),
        ("year", "extract(year FROM ts) + year", false),
        ("date", "ts::date", true),
        ("date", "date::text", false),
        (
            "count",
            "id, count(*) FROM z GROUP BY id ORDER BY count",
            true,
        ),
        ("count", "id FROM z ORDER BY count", false),
        (
            "pg_collation_for",
            "COLLATION FOR (content) FROM z ORDER BY pg_collation_for",
            true,
        ),
        (
            "pg_collation_for",
            "COLLATION FOR (content) FROM z ORDER BY id, abs(pg_collation_for)",
            false,
        ),
        ("content", "xmlparse(content 'a')", true),
        ("content", "xmlparse(content content)", false),
    ] {
        let from = if query.contains(" FROM z") {
            ""
        } else {
            " FROM z"
        };
        let made = view(&format!("SELECT {query}{from}"));
        let dropped = format!("ALTER TABLE z DROP COLUMN {column} CASCADE");
        let schema = folded(&format!("{WORDS}; {made}; {dropped}"));

        assert_eq!(!schema.objects.is_empty(), left, "{column}: {query}");
    }
}

#[test]
fn a_table_is_read_by_the_query_with_its_name() {
    const VIEW: &str = "CREATE VIEW v AS WITH t AS (SELECT a FROM t) SELECT a FROM t";

    let left = objects(Postgres, &[MADE, "DROP TABLE t CASCADE"]);

    assert_eq!(
        objects(Postgres, &[MADE, VIEW, "DROP TABLE t CASCADE"]),
        left
    );
}

#[test]
fn a_recursive_view_reads_itself_by_its_name() {
    for (made, left) in [
        (
            "RECURSIVE VIEW app.t (a, b) AS SELECT a, d FROM u UNION SELECT a, b FROM t",
            true,
        ),
        ("VIEW app.t AS SELECT a, b FROM t", false),
    ] {
        let schema = folded(&format!(
            "{MADE}; CREATE SCHEMA app; CREATE {made}; {DROPPED}"
        ));

        assert_eq!(
            schema.objects.iter().any(|own| own.name == "t"),
            left,
            "{made}"
        );
    }
}

#[test]
fn a_check_takes_a_column_no_step_made_for_one_that_goes() {
    const VIEW: &str = "CREATE VIEW v AS SELECT u.id FROM u JOIN w ON w.id = u.team_id";
    const TRIGGER: &str = "CREATE TRIGGER v BEFORE UPDATE ON u FOR EACH ROW
        WHEN (NEW.team_id = 1) EXECUTE FUNCTION f()";
    const DROPPED: &str = "ALTER TABLE u DROP COLUMN team_id CASCADE";

    for tables in [
        "CREATE TABLE IF NOT EXISTS u (id int); CREATE TABLE w (id int)",
        "CREATE TABLE u (id int); CREATE TABLE w (id int);
            DO $$ BEGIN ALTER TABLE u ADD COLUMN team_id int; END $$",
        "DO $$ BEGIN CREATE TABLE u (id int, team_id int); END $$",
    ] {
        for made in [
            VIEW,
            TRIGGER,
            "CREATE VIEW v AS SELECT team_id FROM (SELECT 1 AS team_id) q JOIN u USING (team_id)",
            "CREATE VIEW v AS SELECT id AS team_id FROM u GROUP BY id, team_id",
        ] {
            assert_passes(Postgres, &[tables, made, DROPPED, made]);
        }
    }
}

#[test]
fn a_body_reads_the_columns_it_names() {
    for (body, expected) in [
        ("(SELECT max(b) FROM t)", true),
        ("(SELECT max(a) FROM t)", false),
        ("(SELECT count(*) FROM u WHERE b = 1)", false),
        ("((SELECT a FROM t) ORDER BY b LIMIT 1)", true),
        ("(SELECT count(*) FROM u JOIN t USING (b))", true),
        (
            "(SELECT count(*) FROM (SELECT a FROM u GROUP BY u.a, a) q, t)",
            false,
        ),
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
pub(super) fn view(query: &str) -> &'static str {
    format!("CREATE VIEW v AS {query}").leak()
}
