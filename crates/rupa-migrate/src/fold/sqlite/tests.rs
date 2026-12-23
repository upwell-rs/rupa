//! Tests of the names in an expression of SQLite.

use super::*;

#[test]
fn only_names_that_can_be_columns_are_found() {
    let cases: [(&str, &[&str]); 15] = [
        (
            "lower(Name) || \"Full \"\"Name\"\"\"",
            &["Name", "Full \"Name\""],
        ),
        ("[a b] = `c``d` AND 'e' > f", &["a b", "c`d", "f"]),
        ("notes.grade IS NOT NULL", &["grade"]),
        ("CAST(grade AS level) COLLATE nocase", &["grade"]),
        ("x'ab' = x AND made < CURRENT_DATE", &["x", "made"]),
        ("CASE WHEN a THEN b ELSE c END", &["a", "b", "c"]),
        ("end > CASE key WHEN 1 THEN end END", &["end", "key", "end"]),
        ("a LIKE 'x' AND like NOT LIKE b", &["a", "like", "b"]),
        ("a BETWEEN 1 AND b OR c IN (d, 2)", &["a", "b", "c", "d"]),
        ("json_extract(data, '$.kind') ->> desc", &["data", "desc"]),
        ("NOT match > 1 OR a", &["match", "a"]),
        ("a IS NULL GLOB b", &["a", "b"]),
        ("a -- b\n + /* c */ d", &["a", "d"]),
        ("1 LIKE a", &["a"]),
        ("a > 'open", &["a"]),
    ];

    for (text, expected) in cases {
        assert_eq!(columns(text), expected, "{text}");
    }
}

#[test]
fn a_renamed_table_is_renamed_before_a_column() {
    assert_eq!(
        moved("t.a > 1 AND main.\"T\".b > t AND 't.a' > t(1)", "t", "u"),
        "\"u\".a > 1 AND main.\"u\".b > t AND 't.a' > t(1)"
    );
}

#[test]
fn a_renamed_column_is_quoted_as_it_was_or_needs_to_be() {
    let cases = [
        ("a > 0 AND \"A\" < 9", "b", "b > 0 AND \"b\" < 9"),
        ("a > 0", "b c", "\"b c\" > 0"),
        ("a > 0", "order", "\"order\" > 0"),
        ("a > 0", "2nd", "\"2nd\" > 0"),
        (
            "[a] > a(1) + t.a",
            "b\"c",
            "\"b\"\"c\" > a(1) + t.\"b\"\"c\"",
        ),
        ("'a' > aa", "b", "'a' > aa"),
    ];

    for (text, to, expected) in cases {
        assert_eq!(renamed(text, "a", to), expected, "{text}");
    }
}
