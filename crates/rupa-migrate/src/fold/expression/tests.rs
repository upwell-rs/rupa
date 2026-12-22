//! Tests of the names in an expression.

use super::*;

#[test]
fn only_names_that_can_be_columns_are_found() {
    let cases: [(&str, &[&str]); 26] = [
        ("lower(name)", &["name"]),
        (
            "\"Full \"\"Name\"\"\" || Title",
            &["Full \"Name\"", "title"],
        ),
        ("app.f(notes.grade)", &["grade"]),
        ("grade::app.level", &["grade"]),
        ("cast(grade as text)", &["grade"]),
        ("extract(year from made)", &["made"]),
        ("(made AT TIME ZONE 'utc') COLLATE zone", &["made"]),
        ("grade > level '1'", &["grade"]),
        ("kind = 'grade' and score > 1", &["kind", "score"]),
        ("made AT LOCAL > at", &["made", "at"]),
        ("made > date '2020-01-01'", &["made"]),
        ("made - interval '1' day > day", &["made", "day"]),
        ("made::interval day to second > hour", &["made", "hour"]),
        ("make_interval(days => days, hours := 1)", &["days"]),
        ("made::time with time zone > time", &["made", "time"]),
        ("made::timestamp without time zone", &["made"]),
        ("c::double precision + precision", &["c", "precision"]),
        ("c::character varying || varying", &["c", "varying"]),
        ("cast(c as national character varying)", &["c"]),
        ("(home).zip = zip", &["home", "zip"]),
        ("homes[1].zip", &["homes"]),
        ("(t.home).zip.code", &["home"]),
        ("kind IS NOT unknown", &["kind"]),
        (
            "CASE WHEN kind THEN user ELSE \"user\" END",
            &["kind", "user"],
        ),
        ("t.user", &["user"]),
        (
            "long_name_of_a_column_that_postgresql_cuts_after_sixty_three_bytes",
            &["long_name_of_a_column_that_postgresql_cuts_after_sixty_three_by"],
        ),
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

    for name in ["The Place", "order", "user", "between", "left"] {
        assert_eq!(renamed("grade", "grade", name), format!("\"{name}\""));
    }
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
        assert_eq!(mentions(text, "touch", Strings::All), expected, "{text}");
    }
}

#[cfg(feature = "schema")]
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

#[cfg(feature = "schema")]
#[test]
fn a_call_is_told_from_a_type_and_a_column() {
    assert_eq!(
        calls("f(a) + app.\"G\"(b) + c::numeric(1, 2) + CAST(d AS varchar(3)) + e"),
        ["f", "G", "cast"]
    );
}
