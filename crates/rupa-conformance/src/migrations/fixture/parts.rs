//! A migration in three parts, and the tables that tell which of them ran
//! and make one fail.

use rupa::core::custom::{CustomType, TypeName};
use rupa::migrate::schema::{ColumnDef, ColumnType, Table, TypeChange, TypeRef, ValuePosition};
use rupa::migrate::{Plan, Planned};

use super::scripts::{Plans, Sql};

/// Creates `log`, which part `n` adds `n` to. The row needs `n` in `gate` when
/// the part commits, and the part needs the table `source_n` while it runs.
pub const CONTROL: &str = "
    CREATE TABLE gate (part INTEGER PRIMARY KEY);
    INSERT INTO gate VALUES (1), (2), (3);
    CREATE TABLE log (part INTEGER REFERENCES gate (part) DEFERRABLE INITIALLY DEFERRED);
    CREATE TABLE source_1 (id INTEGER);
    CREATE TABLE source_2 (id INTEGER);
    CREATE TABLE source_3 (id INTEGER);";

/// [`CONTROL`] for a migration outside a transaction, which has no commit to
/// refuse.
pub const PLAIN_CONTROL: &str = "
    CREATE TABLE log (part INTEGER);
    CREATE TABLE source_1 (id INTEGER);
    CREATE TABLE source_2 (id INTEGER);
    CREATE TABLE source_3 (id INTEGER);";

/// The journal's definition from before migrations had parts, as targets of
/// that time hold it. It never changes: SQLite compares its text.
pub const POSTGRES_JOURNAL: &str = include_str!("journal/postgres.sql");

/// [`POSTGRES_JOURNAL`] on SQLite.
pub const SQLITE_JOURNAL: &str = include_str!("journal/sqlite.sql");

/// The migration after the one in parts.
pub const FINAL: &str = "CREATE TABLE final (id INTEGER);";

rupa::migrate::migration_catalog! {
    /// A plan, or a script.
    pub enum PlanOrSql, error PlanOrSqlError {
        Sql(Planned<Sql>),
        Plan(Planned<Plans>),
    }
}

/// What each part of [`three_parts`] runs. A part that ran can't run again
/// while its table is there.
const STEPS: [&str; 3] = [
    "CREATE TABLE made_1 (id INTEGER); INSERT INTO log VALUES (1); INSERT INTO made_1 SELECT id FROM source_1;",
    "CREATE TABLE made_2 (id INTEGER); INSERT INTO log VALUES (2); INSERT INTO made_2 SELECT id FROM source_2;",
    "CREATE TABLE made_3 (id INTEGER); INSERT INTO log VALUES (3); INSERT INTO made_3 SELECT id FROM source_3;",
];

/// The enum an update adds a label to.
static STATE: CustomType = CustomType::enumeration(&["new", "done"]).named(TypeName::new(
    None,
    "ticket_state",
    r#""ticket_state""#,
));

/// Commits after each part, also after the last.
pub fn three_parts() -> Plan {
    let [one, two, three] = STEPS;

    Plan::new()
        .sql(one)
        .commit()
        .sql(two)
        .commit()
        .sql(three)
        .commit()
}

/// Undoes all of [`three_parts`].
pub fn undo_three_parts() -> Plan {
    Plan::new()
        .sql("DROP TABLE made_1; DROP TABLE made_2; DROP TABLE made_3;")
        .sql("DELETE FROM log;")
}

/// [`three_parts`] with its last part gone.
pub fn two_parts_changed() -> Plan {
    let [one, two, _] = STEPS;

    Plan::new().sql(one).commit().sql(two)
}

/// Creates an enum, a table of it and one row.
pub fn create_states() -> Plan {
    Plan::new()
        .create_type(&STATE)
        .create_table(
            Table::named("tickets").column(ColumnDef::new("state", ColumnType::Custom(&STATE))),
        )
        .sql("INSERT INTO tickets (state) VALUES ('new')")
}

/// Adds a label and, once that is committed, uses it, which PostgreSQL
/// refuses in one transaction.
pub fn add_and_use_a_state() -> Plan {
    Plan::new()
        .alter_type(
            TypeRef::named("ticket_state"),
            TypeChange::AddValue {
                value: "lost",
                position: ValuePosition::Last,
            },
        )
        .commit()
        .sql("UPDATE tickets SET state = 'lost'")
}
