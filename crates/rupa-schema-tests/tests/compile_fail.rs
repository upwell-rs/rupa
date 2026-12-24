//! Code that uses what a migration dropped stops compiling.

#[test]
fn a_dropped_column_is_an_error_where_it_is_used() {
    trybuild::TestCases::new().compile_fail("tests/ui/dropped_column.rs");
}
