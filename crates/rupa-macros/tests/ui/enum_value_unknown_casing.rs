//! `rename_all` takes serde's casings only, and says which there are.

use rupa::EnumValue;

/// A casing that does not exist.
#[derive(EnumValue)]
#[enum_value(rename_all = "Kebab-Case")]
enum Status {
    New,
}

fn main() {}
