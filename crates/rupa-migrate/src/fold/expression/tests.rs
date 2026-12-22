//! Tests of the names in an expression.

use super::*;

#[test]
fn only_names_that_can_be_columns_are_found() {
    let cases: [(&str, &[&str]); 9] = [
        ("lower(name)", &["name"]),
        (
            "\"Full \"\"Name\"\"\" || Title",
            &["Full \"Name\"", "title"],
        ),
        ("app.f(notes.grade)", &["grade"]),
        ("grade::app.level", &["grade"]),
        ("cast(grade as text)", &["grade"]),
        ("extract(year from made)", &["from", "made"]),
        ("(made AT TIME ZONE 'utc') COLLATE zone", &["made", "at"]),
        ("grade > level '1'", &["grade"]),
        ("kind = 'grade' and score > 1", &["kind", "and", "score"]),
    ];

    for (text, expected) in cases {
        assert_eq!(columns(text), expected, "{text}");
    }
}

#[test]
fn a_renamed_column_keeps_the_rest_of_the_text() {
    let cases = [
        ("lower( grade ) -- grade", "lower( place ) -- grade"),
        ("grade(grade) > 'grade'", "grade(place) > 'grade'"),
        ("\"grade\" + GRADE", "place + place"),
        ("notes.grade", "notes.place"),
    ];

    for (text, expected) in cases {
        assert_eq!(renamed(text, "grade", "place"), expected, "{text}");
    }

    assert_eq!(renamed("grade", "grade", "The Place"), "\"The Place\"");
}

#[cfg(feature = "schema")]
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
        assert_eq!(mentions(text, "touch"), expected, "{text}");
    }
}
