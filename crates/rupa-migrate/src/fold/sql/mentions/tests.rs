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
        ("CAST('touch' AS regclass)", true),
        ("regclass 'touch'", true),
        ("of_relation(1, 'app.touch')", true),
        ("pg_relation_size('touch')", true),
        ("nextval(('touch')::regclass)", true),
        ("nextval($$touch$$)", true),
        ("coalesce('touch', 1::regclass)", true),
        ("'touch'::region", false),
        ("nextval('touch'::text)", false),
        ("'touch'", false),
        ("'touch'::text", false),
        ("upper('touch')", false),
        ("lower(a) = 'touch'", false),
        ("a IN ('touch', 'b')", false),
        ("a = ANY (ARRAY['touch'])", false),
        ("coalesce(of_relation(1), 'touch')", false),
        ("(a = 'touch' AND (b = 'touch'))", false),
        ("touch", false),
        ("t.touch > 1", false),
        ("touched()", false),
        ("\"Touch\"()", false),
        ("'to touch'", false),
        ("f() -- touch()", false),
    ];

    for (text, expected) in cases {
        assert_eq!(mentions(text, "touch"), expected, "{text}");
    }
}

#[test]
fn a_string_holds_only_the_parts_of_its_name() {
    assert_eq!(
        strings("nextval('app.\"S\"') + nextval(E's') + nextval($x$s$x$) + upper('b')"),
        ["app", "S", "s", "s"]
    );
}

#[test]
fn a_call_is_told_from_a_type_and_a_column() {
    assert_eq!(
        calls("f(a) + app.\"G\"(b) + c::numeric(1, 2) + CAST(d AS varchar(3)) + e"),
        ["f", "G", "cast"]
    );
}
