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
