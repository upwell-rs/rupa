//! Which columns the rarer forms of a query read, and that none is too much for
//! a fold.

use std::panic::catch_unwind;

use super::super::{fold, folded};
use super::assert_runs;
use super::reads::{DROPPED, MADE, goes, view};
use crate::Engine::Postgres;

/// Queries that read `t.b`.
const READING: [&str; 41] = [
    "SELECT t.a FROM t, JSON_TABLE('[]', '$[*]' PASSING b AS x COLUMNS (k int PATH '$.k')) j",
    "SELECT t.a FROM t, XMLTABLE('/a' PASSING xmlelement(name x, b) COLUMNS k int PATH 'k') j",
    "SELECT t.a FROM t, ROWS FROM (generate_series(1, b), generate_series(1, 2)) g",
    "WITH RECURSIVE r (a, k) AS (SELECT a, b FROM t UNION ALL SELECT a, k FROM r) \
        SEARCH DEPTH FIRST BY a SET o SELECT a FROM r",
    "WITH RECURSIVE r AS (SELECT a FROM t UNION ALL SELECT a FROM r) \
        CYCLE a SET c USING p SELECT 1 AS k FROM r, t WHERE b = 1",
    "SELECT j.b FROM u JOIN t USING (a, b) AS j",
    "SELECT 1 AS k FROM t CROSS JOIN w WHERE b = 1",
    "SELECT t.a FROM w CROSS JOIN u JOIN t ON t.b = w.c",
    "SELECT count(*) FROM t GROUP BY ROLLUP (a, b)",
    "SELECT count(*) FROM t GROUP BY CUBE (a, (b, c))",
    "SELECT count(*) FROM t GROUP BY GROUPING SETS ((a), (a, b), ())",
    "SELECT b(t) FROM t",
    "SELECT column1 FROM (VALUES (1)) x JOIN t ON column1 = b",
    "VALUES ((SELECT max(b) FROM t))",
    "SELECT q.b FROM (VALUES (1, 2)) q (a, b), t WHERE t.b = q.b",
    "SELECT x.b1 FROM (t JOIN w ON w.c = t.a) x (a1, b1)",
    "SELECT t.a FROM t NATURAL JOIN (SELECT d AS b FROM u) q",
    "SELECT t.a FROM t JOIN LATERAL (SELECT u.a FROM u WHERE u.a = t.b) q ON true",
    "SELECT sum(a) OVER (PARTITION BY c ORDER BY abs(b)) AS b FROM t",
    "SELECT a, percentile_cont(0.5) WITHIN GROUP (ORDER BY b) FROM t GROUP BY a",
    "SELECT count(*) FILTER (WHERE b > 1) FROM t",
    "SELECT (ARRAY[a, c])[b] FROM t",
    "SELECT ARRAY(SELECT b FROM w) FROM t",
    "SELECT row_to_json(x) FROM (SELECT * FROM t) x",
    "SELECT a FROM t WHERE (a, c) = (SELECT c, b FROM w LIMIT 1)",
    "SELECT a FROM t WHERE a::text SIMILAR TO b::text",
    "SELECT t.a FROM u JOIN t ON (t.b = u.a) JOIN w USING (c)",
    "SELECT a FROM (WITH q AS (SELECT b AS a FROM t) SELECT a FROM q) s",
    "(SELECT a FROM t ORDER BY b LIMIT 1) UNION SELECT a FROM u",
    "((SELECT a FROM t) ORDER BY b LIMIT 1) UNION ALL (SELECT a FROM u) ORDER BY a",
    "SELECT a FROM u UNION ALL ((SELECT b FROM t) UNION ALL (SELECT c FROM w) ORDER BY b)",
    "(SELECT a FROM u) EXCEPT ((SELECT a AS k FROM t ORDER BY b) LIMIT 1) ORDER BY a",
    "WITH q AS ((SELECT a FROM t ORDER BY b LIMIT 1) UNION ALL (SELECT d FROM u)) SELECT a FROM q",
    "WITH x (b) AS ((SELECT a FROM t) ORDER BY b) SELECT b FROM x",
    "WITH x (b) AS (((SELECT a FROM t) ORDER BY b) UNION SELECT c FROM w) SELECT b FROM x",
    "SELECT a FROM t WHERE a IN ((SELECT c FROM w) ORDER BY b)",
    "SELECT a FROM t WHERE a IN (SELECT c FROM w UNION ((VALUES (1)) ORDER BY b))",
    "SELECT a FROM t WHERE a IN (WITH q AS (SELECT a AS b FROM t) \
        SELECT b FROM q UNION ((VALUES (1)) ORDER BY b))",
    "SELECT a FROM u WHERE a = ANY ((SELECT a FROM t) UNION (SELECT b FROM t) ORDER BY a)",
    "SELECT (SELECT 1 UNION (SELECT b) LIMIT 1) FROM t",
    "WITH x AS (SELECT 1 AS k) (SELECT b FROM t) UNION (SELECT k FROM x) ORDER BY b",
];

/// Queries that name `t` and a `b`, but don't read `t.b`.
const SPARING: [&str; 41] = [
    "SELECT j.b FROM t, JSON_TABLE('[]', '$[*]' COLUMNS (o FOR ORDINALITY, b int PATH '$.b' \
        DEFAULT 1 ON EMPTY, NESTED PATH '$.c' COLUMNS (e int EXISTS PATH '$.e'))) j",
    "SELECT j.b FROM t, XMLTABLE('/a' PASSING '<a/>' COLUMNS b int PATH 'b' DEFAULT 1 NOT NULL) j",
    "SELECT g.b FROM t, ROWS FROM (generate_series(1, 2)) g (b)",
    "SELECT k FROM t, ROWS FROM (json_to_record('{}') AS (k int, b int)) g",
    "WITH RECURSIVE r AS (SELECT a FROM t UNION ALL SELECT a FROM r) \
        SEARCH BREADTH FIRST BY a SET b SELECT 1 AS k FROM r WHERE b IS NULL",
    "WITH RECURSIVE r AS (SELECT a FROM t UNION ALL SELECT a FROM r) \
        CYCLE a SET b TO 1 DEFAULT 0 USING p SELECT b FROM r",
    "SELECT b.a FROM u JOIN t USING (a) AS b",
    "SELECT u.b FROM t CROSS JOIN u",
    "SELECT t.a FROM t CROSS JOIN w JOIN u ON u.b = w.c",
    "SELECT c AS b, count(*) FROM t GROUP BY ROLLUP (c) ORDER BY b",
    "SELECT c AS b FROM w GROUP BY CUBE (b)",
    "SELECT a FROM t GROUP BY GROUPING SETS ((a), ())",
    "SELECT b(u) FROM t, u",
    "SELECT column1 AS b FROM (VALUES (1)) x, w ORDER BY b",
    "SELECT q.b FROM (VALUES (1, 2)) q (a, b), t",
    "SELECT x.b FROM (t JOIN w ON w.c = t.a) x (b, k)",
    "SELECT * FROM (SELECT a FROM t) q NATURAL JOIN u",
    "SELECT t.a FROM t CROSS JOIN LATERAL (SELECT u.b AS z FROM u) q",
    "SELECT sum(a) OVER (b ROWS UNBOUNDED PRECEDING) FROM t WINDOW b AS (ORDER BY c)",
    "SELECT a, percentile_cont(0.5) WITHIN GROUP (ORDER BY c) b FROM t GROUP BY a",
    "SELECT (ARRAY[a, c])[1] b FROM t",
    "SELECT ARRAY(SELECT b FROM u) FROM t",
    "SELECT row_to_json(x) FROM (SELECT a FROM t) x",
    "SELECT x.a FROM (SELECT a FROM t GROUP BY t.*, a) x",
    "SELECT a FROM t WHERE 'a' LIKE 'b' ESCAPE 'c'",
    "SELECT a FROM t ORDER BY a FETCH FIRST 1 ROW ONLY",
    "SELECT x.b FROM u x TABLESAMPLE system (50), t",
    "SELECT interval '1' day b FROM t",
    "(SELECT a AS b FROM t) UNION (SELECT a FROM t) ORDER BY b",
    "(SELECT a AS b, c FROM t) UNION ALL SELECT a, c FROM t ORDER BY b",
    "SELECT a FROM u UNION ALL ((SELECT b FROM u) UNION ALL (SELECT a FROM t) ORDER BY b)",
    "(SELECT b FROM u) EXCEPT (SELECT t.a FROM t CROSS JOIN u) ORDER BY b",
    "SELECT b FROM u UNION ALL (SELECT b FROM generate_series(1, 3) b)",
    "WITH t AS ((SELECT a, b FROM u) UNION (SELECT c, e FROM w)) SELECT b FROM t",
    "WITH t (a, b) AS (((SELECT a, d FROM u))) SELECT b FROM t",
    "WITH x (b) AS ((SELECT a FROM t) UNION (SELECT c FROM w) ORDER BY a) SELECT b FROM x",
    "SELECT a FROM t WHERE a IN ((SELECT a AS b FROM t) EXCEPT ((SELECT b FROM u) ORDER BY b) \
        ORDER BY b LIMIT 1)",
    "SELECT a FROM t WHERE a IN ((WITH t AS (SELECT a, d AS b FROM u) SELECT b FROM t) ORDER BY b)",
    "SELECT EXISTS ((SELECT a AS b FROM t) INTERSECT (SELECT a FROM t) ORDER BY b) AS k",
    "WITH x AS (SELECT 1 AS k) (SELECT a AS b FROM t) UNION (SELECT k FROM x) ORDER BY b",
    "((SELECT a AS b FROM t) UNION SELECT a FROM t) ORDER BY b",
];

/// How many changed queries are read.
const MUTATIONS: usize = 1500;

/// How deep a query nests that would take ages if each level took twice as long
/// as the next.
const DEEP: usize = 60;

#[test]
fn each_form_reads_the_columns_postgres_finds() {
    let wrong: Vec<_> = READING
        .iter()
        .filter(|query| !goes(view(query)))
        .chain(SPARING.iter().filter(|query| goes(view(query))))
        .collect();

    assert_eq!(wrong, Vec::<&&str>::new());
}

#[test]
fn a_query_of_with_that_starts_in_parentheses_calls_nothing() {
    const VIEW: &str = "CREATE MATERIALIZED VIEW v AS WITH x (a) AS (
        (SELECT a FROM t ORDER BY b LIMIT 1) UNION ALL (SELECT d FROM u LIMIT 1)
    ) SELECT * FROM x";

    assert_runs(Postgres, &[MADE, VIEW]);
}

#[test]
fn a_changed_query_is_read_or_refused() {
    let queries: Vec<Vec<&str>> = READING
        .iter()
        .chain(&SPARING)
        .chain(&["SELECT * FROM t , u , w NATURAL TABLE t"])
        .map(|query| query.split_inclusive([' ', '(', ')', ',', '.']).collect())
        .collect();
    let mut seed = 0x9E37_79B9_u32;
    let mut pick = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;

        seed as usize % below.max(1)
    };

    for round in 0..MUTATIONS {
        let mut words = queries[round % queries.len()].clone();
        let changes = round / queries.len() % 4;

        for _ in 0..changes {
            let (at, to) = (pick(words.len()), pick(words.len()));

            match pick(4) {
                0 => drop(words.remove(at)),
                1 => words.insert(to, words[at]),
                2 => words.swap(at, to),
                _ => {
                    let other = &queries[pick(queries.len())];

                    words.insert(at, other[pick(other.len())]);
                }
            }
        }

        let made = format!("CREATE VIEW v AS {}", words.concat());

        assert!(
            catch_unwind(|| drop(fold(&[MADE, &made, DROPPED]))).is_ok(),
            "{made}"
        );
    }
}

#[test]
fn a_deep_query_takes_no_longer_with_each_level() {
    let nested = |open: &str, close: &str| {
        format!("SELECT {}a{} FROM t", open.repeat(DEEP), close.repeat(DEEP))
    };
    let chained = |join: &str| {
        let steps = (1..=DEEP).map(|at| {
            let before = at - 1;

            format!(", x{at} AS (SELECT * FROM x{before} l {join} x{before} r)")
        });

        format!(
            "WITH x0 AS (SELECT a FROM t){} SELECT 1 AS k FROM x{DEEP}",
            steps.collect::<String>()
        )
    };

    for query in [
        nested("((SELECT ", " FROM t LIMIT 1) + 1)"),
        nested("((SELECT ((", ")) FROM t LIMIT 1))"),
        nested("CASE WHEN a = 1 THEN 2 ELSE ", " END"),
        chained("NATURAL JOIN"),
        chained("CROSS JOIN"),
    ] {
        let schema = folded(&format!("{MADE}; {}; {DROPPED}", view(&query)));

        assert!(schema.objects.iter().any(|own| own.name == "v"), "{query}");
    }
}
