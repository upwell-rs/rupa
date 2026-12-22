//! Sequences of plans every listed engine runs, though names in them are
//! dropped, made again, or spelled another way: the catalog check must let
//! each through.

use rupa::DialectId;
use rupa::migrate::Plan;

mod tables;
mod types;

/// Migrations a database runs one after another.
pub struct Scenario {
    /// What they show.
    pub name: &'static str,
    /// The dialects that run them.
    pub dialects: &'static [DialectId],
    /// The plan of each migration, in order.
    pub plans: &'static [fn() -> Plan],
    /// Whether they also fold into the schema the database then has. A SQL
    /// step or an object under two names doesn't.
    pub folds: bool,
}

/// Every scenario.
pub fn scenarios() -> impl Iterator<Item = &'static Scenario> {
    tables::SCENARIOS.iter().chain(types::SCENARIOS)
}
