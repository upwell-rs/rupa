//! Which dialects have catalog queries.

use std::convert::Infallible;

use super::*;

#[test]
fn a_dialect_without_a_catalog_is_refused() {
    let error = queries::<Infallible>(DialectId::Memory).expect_err("nothing to read");

    assert!(matches!(error, ReadError::Dialect(DialectId::Memory)));
}
