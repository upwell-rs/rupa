//! Create the tickets, with an enum and a set of it.

use rupa::migrate::schema::{ColumnDef, ColumnType, Table};
use rupa::migrate::{Plan, PlannedMigration};
use rupa::EnumValue as _;
use rupa::core::custom::CustomType;

use crate::{Status, Ticket};

/// A planned migration whose columns name an enum, which SQLite stores as
/// text and as bits.
#[derive(Debug)]
pub struct CreateTickets;

impl PlannedMigration for CreateTickets {
    fn plan(&self) -> Plan {
        let mut tickets = Table::of::<Ticket>();
        let seen = const { &CustomType::set(Status::TYPE) };

        tickets
            .columns
            .push(ColumnDef::new("seen", ColumnType::Custom(seen)));

        Plan::new().create_type(Status::TYPE).create_table(tickets)
    }
}
