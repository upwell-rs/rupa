//! Generates the `primary` and `portable` migration catalogs for the schema
//! generator tests.

use rupa_build::Migrations;

/// The sets of `schema_change!` migrations, which the conformance suite
/// holds and runs too.
const CHANGES: &str = "../../rupa-conformance/src/migrations/fixture/changes";

fn main() -> Result<(), rupa_build::Error> {
    for set in ["steps", "unique", "composite"] {
        Migrations::new(set)
            .dir(format!("{CHANGES}/{set}"))
            .compile()?;
    }

    Migrations::new("primary").compile()?;
    Migrations::new("portable").dir("portable").compile()?;
    Migrations::new("sql").dir("sql").compile()?;

    Migrations::new("enums").dir("enums").compile()
}
