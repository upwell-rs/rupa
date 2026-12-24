//! The generated code uses the application's `Priority` for
//! `sales.priority`, so an enum of other labels stops the build.

/// What the generator wrote for the PostgreSQL server, as pinned.
mod schema {
    #[allow(unused_imports)]
    use rupa::__schema_alias::*;

    include!("../generated/postgres.rs");
}

/// `sales.priority` has `low` and `high`, not `urgent`.
#[derive(rupa::EnumValue, Debug, Clone, Copy, PartialEq)]
#[enum_value(schema = "sales", name = "priority", rename_all = "lowercase")]
pub enum Priority {
    Low,
    Urgent,
}

fn main() {}
