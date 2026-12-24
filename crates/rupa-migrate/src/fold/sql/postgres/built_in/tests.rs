//! Tests of the list of PostgreSQL's own functions.

use super::*;

#[test]
fn the_names_are_sorted() {
    assert!(BUILT_IN.is_sorted_by(|a, b| a < b));
    assert!(
        BUILT_IN
            .iter()
            .all(|own| !own.contains(|c: char| c.is_ascii_uppercase()))
    );
}

#[test]
fn a_name_is_found_in_any_case() {
    for name in ["abs", "Row_Number", "XPATH_EXISTS", "trim"] {
        assert_eq!(
            built_in(name),
            Some(name.to_ascii_lowercase().as_str()),
            "{name}"
        );
    }
}

#[test]
fn what_runs_sql_or_changes_something_isnt_listed() {
    for name in [
        "cursor_to_xml",
        "database_to_xml",
        "lo_unlink",
        "pg_read_file",
        "pg_terminate_backend",
        "query_to_xml",
        "query_to_xml_and_xmlschema",
        "schema_to_xml",
        "set_config",
        "table_to_xml",
        "ts_rewrite",
        "ts_stat",
        "",
    ] {
        assert_eq!(built_in(name), None, "{name}");
    }
}
