//! Columns that default to the raw current time, and their repair on SQLite.

use chrono::{DateTime, NaiveTime, Utc};
use rupa::migrate::schema::{ColumnDef, ColumnDefault, Index, Table};
use rupa::migrate::{Metadata, MigrationInfo, Plan, PlannedMigration as _};

use super::planned;

/// A reading, dated by the raw current time until it is repaired.
#[derive(Debug, Clone, PartialEq, rupa::Entity)]
#[entity(table = "readings", insert)]
pub struct Reading {
    #[id]
    pub id: i64,
    #[column(generated)]
    pub at: DateTime<Utc>,
    #[column(generated)]
    pub clock: NaiveTime,
}

fn create(default: fn(&'static str) -> ColumnDefault) -> Plan {
    Plan::new()
        .create_table(
            Table::of::<Reading>()
                .column(ColumnDef::of(Reading::AT).default(default("CURRENT_TIMESTAMP")))
                .column(ColumnDef::of(Reading::CLOCK).default(default("CURRENT_TIME"))),
        )
        .create_index(Index::on("readings_at", Reading::AT))
}

/// Creates the readings with the raw defaults, which SQLite refuses.
pub fn create_readings_raw() -> Plan {
    create(ColumnDefault::Sql)
}

/// [`create_readings_raw`] as it is written once it is applied.
pub fn create_readings_verbatim() -> Plan {
    create(ColumnDefault::Verbatim)
}

rupa::schema_change! {
    /// The repair `docs/migrations.md` has for SQLite.
    RepairReadings;

    up {
        create_table "readings_new" {
            #[id] id: i64,
            #[column(default = now)] at: chrono::DateTime<chrono::Utc>,
            #[column(default = now)] clock: chrono::NaiveTime,
        }
        sql "INSERT INTO readings_new (id, at, clock)
             SELECT id,
                    CASE WHEN at LIKE '____-__-__ %'
                         THEN strftime('%Y-%m-%dT%H:%M:%f000Z', at) ELSE at END,
                    CASE WHEN length(clock) = 8 THEN clock || '.000000' ELSE clock END
             FROM readings";
        drop_table "readings";
        rename_table "readings_new" to "readings";
        create_index "readings_at" on "readings" (at);
    }
}

impl MigrationInfo for RepairReadings {
    fn info(&self) -> &'static Metadata {
        planned("2")
    }
}

/// Rewrites the readings SQLite dated, and their defaults.
pub fn repair_readings() -> Plan {
    RepairReadings.plan()
}
