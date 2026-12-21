//! Two variants of an enum column cannot share a label: one read back could
//! be either.

use rupa::EnumValue;

/// Two variants renamed to one label.
#[derive(EnumValue)]
enum Renamed {
    New,
    #[enum_value(rename = "done")]
    Shipped,
    #[enum_value(rename = "done")]
    Delivered,
}

/// Two variants that `rename_all` gives one label.
#[derive(EnumValue)]
#[enum_value(rename_all = "lowercase")]
enum Cased {
    InStock,
    Instock,
}

fn main() {}
