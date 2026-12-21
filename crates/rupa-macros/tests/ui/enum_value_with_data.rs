//! An enum column stores labels, so its variants have no fields.

use rupa::EnumValue;

/// A variant with an unnamed field.
#[derive(EnumValue)]
enum Tuple {
    New,
    Shipped(String),
}

/// A variant with a named field.
#[derive(EnumValue)]
enum Named {
    New,
    Shipped { to: String },
}

/// A struct, which has no variants.
#[derive(EnumValue)]
struct Status {
    label: String,
}

fn main() {}
