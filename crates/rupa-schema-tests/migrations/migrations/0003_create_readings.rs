//! Create the readings table from its entity.

use rupa::migrate::schema::{Index, Table};
use rupa::migrate::{Plan, PlannedMigration};
use rupa::Relation;

use crate::Reading;

/// A planned migration: plain data, rendered for the session's dialect.
#[derive(Debug)]
pub struct CreateReadings;

impl PlannedMigration for CreateReadings {
    fn plan(&self) -> Plan {
        Plan::new()
            .create_table(Table::of::<Reading>())
            .create_index(Index::on("readings_note", Reading::NOTE_ID))
    }

    fn down(&self) -> Option<Plan> {
        Some(
            Plan::new()
                .drop_index(Reading::TABLE, "readings_note")
                .drop_table(Reading::TABLE),
        )
    }
}
