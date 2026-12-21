//! Label order with and without a PostgreSQL type.

use rupa_core::custom::{CustomType, TypeName};

use super::*;

/// Labels whose declaration order is the reverse of their text order.
const LABELS: &[&str] = &["new", "done"];

/// An enum without a PostgreSQL type, stored as text.
static UNNAMED: CustomType = CustomType::enumeration(LABELS);

/// An enum stored as the PostgreSQL type `status`.
static NAMED: CustomType =
    CustomType::enumeration(LABELS).named(TypeName::new(None, "status", r#""status""#));

/// The order of `new` against `done` in `ty`.
fn new_against_done(ty: &'static CustomType) -> Ordering {
    labels(EnumLabel::new(ty, 0), EnumLabel::new(ty, 1))
}

#[test]
fn a_named_type_orders_by_declaration() {
    assert_eq!(new_against_done(&NAMED), Ordering::Less);
}

#[test]
fn a_type_without_a_name_orders_by_text() {
    assert_eq!(new_against_done(&UNNAMED), Ordering::Greater);
}
