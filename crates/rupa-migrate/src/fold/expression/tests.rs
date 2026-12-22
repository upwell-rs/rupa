//! Tests of the names in an expression.

use super::*;

#[test]
fn only_names_that_can_be_columns_are_found() {
    let cases: [(&str, &[&str]); 8] = [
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
