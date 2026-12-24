//! Tests of reading the parts and condition of a CREATE INDEX.

use super::*;

fn check(sql: &str, parts: &[&str], predicate: Option<&str>) {
    let definition = Definition::parse(sql).expect("the statement tokenizes");

    assert_eq!(definition.parts, parts, "{sql}");
    assert_eq!(definition.predicate, predicate, "{sql}");
}

#[test]
fn parts_lose_their_order_and_keep_everything_else() {
    check(
        "CREATE UNIQUE INDEX \"a (b\" ON t (a, lower(b) COLLATE NOCASE DESC, substr(c, 1, 2) asc)",
        &["a", "lower(b) COLLATE NOCASE", "substr(c, 1, 2)"],
        None,
    );
}

#[test]
fn an_order_is_told_from_a_column_of_that_name() {
    let keeps = |part: &str, kept: &str| {
        check(&format!("CREATE INDEX i ON t({part})"), &[kept], None);
        check(
            &format!("CREATE INDEX i ON t(a, {part}, b DESC)"),
            &["a", kept, "b"],
            None,
        );
    };

    for whole in [
        "desc",
        "a || desc",
        "a IS NOT DISTINCT FROM desc",
        "NOT asc",
        "a LIKE desc",
        "a || match",
        "1. + desc",
        "a + 1.",
        "a + 10",
        "a || 'x'",
        "a NOTNULL",
        "a COLLATE nocase",
        "CASE desc WHEN asc THEN desc ELSE desc END",
        "(a || desc)",
        "like",
    ] {
        keeps(whole, whole);
        keeps(&format!("{whole} DESC"), whole);
        keeps(&format!("{whole} asc /* , why */"), whole);
        keeps(&format!("{whole} /* why */ DESC -- ), why\n"), whole);
    }
}

#[test]
fn quotes_and_comments_hide_punctuation() {
    check(
        "CREATE INDEX [i)] ON t -- (not, this)\n ( coalesce(a, '),(') /* , */ , \"desc\" DESC )\n WHERE a <> 'WHERE' ",
        &["coalesce(a, '),(')", "\"desc\""],
        Some("a <> 'WHERE'"),
    );
}

#[test]
fn a_condition_starts_after_the_parts() {
    check(
        "CREATE INDEX i ON t(a) where(b, 1) > (1, 2) -- why",
        &["a"],
        Some("(b, 1) > (1, 2)"),
    );
}

#[test]
fn an_unclosed_quote_is_an_error() {
    assert!(Definition::parse("CREATE INDEX i ON t ('a)").is_err());
}
