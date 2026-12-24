//! What an unnamed index is called after its expressions, and which of them
//! are columns.

use super::{assert_unreadable, fold, folded, table};
use crate::DatabaseIndexPart;

const TABLE: &str = "CREATE TYPE pair AS (zip text);
    CREATE TABLE t (a text, b text, c int, at timestamp, n int[], p pair);";

#[test]
fn an_index_is_named_as_postgresql_names_it() {
    let cases = [
        ("((CASE WHEN c > 1 THEN a ELSE b END))", "b"),
        ("((CASE WHEN c > 1 THEN a ELSE 'x'::text END))", "case"),
        (
            "((CASE WHEN c > 1 THEN a ELSE CASE c WHEN 2 THEN b ELSE a END END))",
            "a",
        ),
        (
            "((CASE WHEN c > 1 THEN CASE WHEN c > 2 THEN b ELSE a END END))",
            "case",
        ),
        ("((CASE WHEN c > 1 THEN a ELSE b END || b))", "expr"),
        ("(((CASE WHEN c > 1 THEN a END)::varchar))", "varchar"),
        ("((at AT TIME ZONE 'utc'))", "timezone"),
        ("(((at AT TIME ZONE 'utc')::date))", "timezone"),
        ("((at AT TIME ZONE 'utc' AT TIME ZONE 'cet'))", "timezone"),
        ("((at AT LOCAL))", "timezone"),
        ("((at AT TIME ZONE 'utc' + interval '1 day'))", "expr"),
        ("((lower(a) COLLATE \"C\"))", "lower"),
        ("((n[1]))", "n"),
        ("(((n[1])::text))", "n"),
        ("(((p).zip))", "zip"),
        ("(((t.p).zip::text))", "zip"),
        ("(((p).zip || a))", "expr"),
        ("(((c + 1)::bigint::text))", "text"),
        ("((CAST(CAST(c + 1 AS bigint) AS text)))", "text"),
        ("((CAST(lower(a) AS varchar(5))))", "lower"),
        ("(trim(a))", "btrim"),
        ("(trim(leading 'x' from a))", "ltrim"),
        ("((trim(trailing from a)))", "rtrim"),
        ("((ARRAY[a, b]))", "array"),
        ("(((a, b)::pair))", "row"),
        ("((date '2020-01-01'))", "date"),
        ("((NOT (c > 1)))", "expr"),
        ("((-c::bigint))", "expr"),
        ("(((c + 1)::float(20)))", "float4"),
        ("(((c + 1)::double precision))", "float8"),
        ("(((c + 1)::smallint))", "int2"),
        ("(((c + 1)::decimal(5, 2)))", "numeric"),
        ("(((a || '')::bit varying(3)))", "varbit"),
        ("(((a || '')::national char(3)))", "bpchar"),
        ("(((a || '')::time with time zone))", "timetz"),
        ("(((a || '')::timestamp (3) with time zone))", "timestamptz"),
        ("(((a || '')::\"char\"))", "char"),
        ("(((a || '')::public.pair))", "pair"),
        (
            "(lower(a), (lower(b)), (c + 1), (c + 2))",
            "lower_lower1_expr_expr1",
        ),
    ];

    for (key, label) in cases {
        let schema = folded(&format!("{TABLE} CREATE INDEX ON t {key};"));

        assert_eq!(
            table(&schema, "t").indexes[0].name,
            format!("t_{label}_idx"),
            "{key}"
        );
    }
}

#[test]
fn a_name_that_takes_an_operators_precedence_to_find_is_refused() {
    for key in ["((a IS NORMALIZED))", "(((at, at) OVERLAPS (at, at)))"] {
        let script = |name| format!("{TABLE} CREATE INDEX {name} ON t {key};");

        assert!(fold(&[&script("")]).is_err(), "{key}");
        assert!(fold(&[&script("named")]).is_ok(), "{key}");
    }
}

#[test]
fn a_column_in_parentheses_is_a_column() {
    let column = |name: &str| DatabaseIndexPart::Column(name.to_owned());

    for key in ["((a))", "(((a)))", "((a COLLATE \"C\") DESC)", "((t.a))"] {
        let schema = folded(&format!(
            "{TABLE} CREATE INDEX ON t {key}; ALTER TABLE t ADD EXCLUDE ((c) WITH =);"
        ));
        let mut parts = table(&schema, "t")
            .indexes
            .iter()
            .flat_map(|index| &index.parts);

        assert!(parts.any(|part| *part == column("a")), "{key}: {schema:?}");
        assert!(
            table(&schema, "t")
                .indexes
                .iter()
                .all(|index| index.parts != [DatabaseIndexPart::Expression("c".to_owned())]),
            "{schema:?}"
        );
    }

    let schema = folded(&format!("{TABLE} CREATE INDEX ON t ((current_user));"));

    assert_eq!(
        table(&schema, "t").indexes[0].parts,
        [DatabaseIndexPart::Expression("current_user".to_owned())]
    );
}

#[test]
fn an_expression_nested_too_deep_to_look_into_needs_a_name_of_its_own() {
    let parentheses = |depth| format!("{}a{}", "(".repeat(depth), ")".repeat(depth));
    let cases = |depth| {
        (0..depth).fold("a".to_owned(), |inner, _| {
            format!("CASE WHEN c > 1 THEN b ELSE {inner} END")
        })
    };
    let nestings: [&dyn Fn(usize) -> String; 2] = [&parentheses, &cases];

    for nested in nestings {
        let script =
            |name: &str, depth| format!("{TABLE} CREATE INDEX {name} ON t (({}));", nested(depth));
        let schema = folded(&script("", 64));

        assert_eq!(table(&schema, "t").indexes[0].name, "t_a_idx");
        assert_unreadable(&[&script("", 65)]);
        folded(&script("named", 65));
    }
}
