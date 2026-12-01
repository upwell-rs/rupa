use super::*;

#[test]
fn a_blank_variable_keeps_the_pinned_default() {
    assert_eq!(tag("RUPA_TEST_IMAGES_UNSET_VARIABLE", POSTGRES), POSTGRES);
}

#[test]
fn server_versions_read_their_major_and_minor() {
    let cases = [
        ("15.20", Some((15, 20))),
        ("8.0.46", Some((8, 0))),
        ("19.0 (Debian 19.0-1.pgdg13+1)", Some((19, 0))),
        ("PostgreSQL 15.20 on x86_64-pc-linux-musl", Some((15, 20))),
        ("8.4.13-log", Some((8, 4))),
        ("19", Some((19, 0))),
        ("unknown", None),
    ];

    for (text, expected) in cases {
        assert_eq!(version(text), expected, "{text}");
    }
}

#[test]
fn a_server_runs_only_cases_at_or_below_its_version() {
    assert!(requires("case", (15, 0), (15, 0), "the same version"));
    assert!(requires("case", (19, 0), (15, 0), "a newer major"));
    assert!(!requires("case", (14, 9), (15, 0), "an older major"));
    assert!(!requires("case", (8, 0), (8, 4), "an older minor"));
}

#[test]
fn a_server_runs_only_cases_below_a_removal() {
    assert!(requires_before("case", (15, 20), (19, 0), "an older major"));
    assert!(!requires_before(
        "case",
        (19, 0),
        (19, 0),
        "the removing major"
    ));
    assert!(!requires_before("case", (20, 1), (19, 0), "a newer major"));
}
