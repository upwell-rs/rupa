//! Code that uses what a migration dropped stops compiling, and so does an
//! application's enum whose labels aren't the database's.

/// One test for every case: each test runs in its own process, and trybuild's
/// lock between processes gives way on a busy machine.
#[test]
fn code_the_schema_does_not_allow_is_an_error() {
    let cases = trybuild::TestCases::new();

    cases.compile_fail("tests/ui/dropped_column.rs");
    cases.compile_fail("tests/ui/existing_other_labels.rs");
}
