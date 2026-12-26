//! Assertions shared by the tests of several modules.

use std::error::Error;

/// Asserts that no error in `error`'s chain contains the password.
pub(crate) fn assert_hides_the_password(error: &dyn Error) {
    let mut source = Some(error);

    while let Some(current) = source {
        assert!(!format!("{current}").contains("s3cret"), "{current}");
        assert!(!format!("{current:?}").contains("s3cret"), "{current:?}");
        source = current.source();
    }
}
