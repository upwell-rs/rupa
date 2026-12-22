//! Tests of what an expression names besides columns.

use super::*;

#[test]
fn a_name_that_isnt_a_columns_is_mentioned() {
    let cases = [
        ("touch()", true),
        ("app.touch(1)", true),
        ("touch.f(1)", true),
        ("''::touch", true),
        ("touch 'a'", true),
        ("\"touch\"()", true),
        ("nextval('touch')", true),
        ("nextval('app.\"touch\"'::regclass)", true),
        ("touch", false),
        ("t.touch > 1", false),
        ("touched()", false),
        ("\"Touch\"()", false),
        ("'to touch'", false),
        ("f() -- touch()", false),
    ];

    for (text, expected) in cases {
        assert_eq!(mentions(text, "touch", Strings::All), expected, "{text}");
    }
}

#[test]
fn a_relation_is_only_named_by_a_string_of_that_type() {
    for (text, expected) in [
        ("NULL::touch", true),
        ("'app.touch'::regclass", true),
        ("'touch'", false),
        ("'touch'::text", false),
        ("nextval('touch')", false),
    ] {
        let named = mentions(text, "touch", Strings::Relations);

        assert_eq!(named, expected, "{text}");
    }
}

#[test]
fn a_call_is_told_from_a_type_and_a_column() {
    assert_eq!(
        calls("f(a) + app.\"G\"(b) + c::numeric(1, 2) + CAST(d AS varchar(3)) + e"),
        ["f", "G", "cast"]
    );
}
