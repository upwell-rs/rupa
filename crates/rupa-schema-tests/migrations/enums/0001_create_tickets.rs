//! Create the tickets, with an enum and a set of it.

use rupa::EnumValue as _;
use rupa::migrate::{Plan, PlannedMigration};

use crate::Status;

/// A planned migration whose columns name an enum, which SQLite stores as
/// text and as bits.
#[derive(Debug)]
pub struct CreateTickets;

impl PlannedMigration for CreateTickets {
    fn plan(&self) -> Plan {
        Plan::new()
            .create_type(Status::TYPE)
            .create_table(crate::tickets())
    }
}
