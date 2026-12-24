//! Columns that default to the current date and time.

use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use rupa::migrate::Plan;
use rupa::migrate::schema::{ColumnDef, ColumnDefault, Table};

/// One insert, dated by the database in every type that can hold it.
#[derive(Debug, Clone, PartialEq, rupa::Entity)]
#[entity(table = "stamps", insert)]
pub struct Stamp {
    #[id]
    pub id: i64,
    #[column(generated)]
    pub at: DateTime<Utc>,
    #[column(generated)]
    pub local: NaiveDateTime,
    #[column(generated)]
    pub day: NaiveDate,
    #[column(generated)]
    pub clock: NaiveTime,
    #[column(generated)]
    pub seen: Option<DateTime<Utc>>,
}

/// Creates the stamps, whose dates and times all default to now.
pub fn create_stamps() -> Plan {
    let now = |column: ColumnDef| column.default(ColumnDefault::Now);

    Plan::new().create_table(
        Table::of::<Stamp>()
            .column(now(ColumnDef::of(Stamp::AT)))
            .column(now(ColumnDef::of(Stamp::LOCAL)))
            .column(now(ColumnDef::of(Stamp::DAY)))
            .column(now(ColumnDef::of(Stamp::CLOCK)))
            .column(now(ColumnDef::of(Stamp::SEEN))),
    )
}

/// A visit, dated by a column its table got later.
#[derive(Debug, Clone, PartialEq, rupa::Entity)]
#[entity(table = "visits", insert)]
pub struct Visit {
    #[id]
    pub id: i64,
    #[column(generated)]
    pub at: DateTime<Utc>,
}

/// Creates the visits without their date, with one row.
pub fn create_visits() -> Plan {
    Plan::new()
        .create_table(Table::of::<Visit>().without("at"))
        .sql("INSERT INTO visits (id) VALUES (1);")
}

/// Adds the date to the visits, now for those there are.
pub fn date_visits() -> Plan {
    Plan::new().add_column_to(
        <Visit as rupa::Relation>::TABLE,
        ColumnDef::of(Visit::AT).default(ColumnDefault::Now),
    )
}
