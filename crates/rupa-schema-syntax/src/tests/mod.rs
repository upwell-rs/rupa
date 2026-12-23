//! Tests of what `schema_change!` reads and refuses, and what the tests of
//! the crate share.

use syn::{DeriveInput, parse_str};

use super::SchemaChange;

mod reading;
mod refused;

/// Every reason `parse` refuses the type `source` declares.
pub(crate) fn refusals(
    source: &str,
    parse: impl Fn(&DeriveInput) -> syn::Result<()>,
) -> Vec<String> {
    let input = parse_str(source).expect("a type");

    match parse(&input) {
        Ok(()) => panic!("`{source}` should be refused"),
        Err(e) => e.into_iter().map(|e| e.to_string()).collect(),
    }
}

/// The migration of `up` and, after it, any `down { .. }`.
fn change(up: &str) -> syn::Result<SchemaChange> {
    parse_str(&format!("pub Change; up {{ {up} }}"))
}
