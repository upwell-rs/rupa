//! Code that uses what a migration dropped stops compiling, and so does an
//! application's enum whose labels aren't the database's.

#[test]
fn a_dropped_column_is_an_error_where_it_is_used() {
    trybuild::TestCases::new().compile_fail("tests/ui/dropped_column.rs");
}

#[test]
fn an_existing_enum_of_other_labels_is_an_error() {
    trybuild::TestCases::new().compile_fail("tests/ui/existing_other_labels.rs");
}
