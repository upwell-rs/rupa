//! Generating from the migrations gives the types their database does.

use rupa::drivers::sqlite::SqliteExecutor;
use rupa::migrate::SchemaEffect;
use rupa::migrate::sync::Session as _;
use rupa::{Execute as _, get, insert};
use rupa_schema_tests_migrations::{enums, primary};

/// The types of the `enums` stream, generated without a database.
mod tickets {
    rupa::include_schema!("enums");
}

/// The application's enums, whose discriminants are the bits it stores.
mod application {
    use enumset::{EnumSet, EnumSetType};

    /// The state of a ticket.
    #[derive(Debug, EnumSetType, rupa::EnumValue)]
    #[enum_value(name = "status", rename_all = "lowercase")]
    pub enum Status {
        /// Not dealt with.
        Open = 1,
        /// Dealt with.
        Done = 0,
    }

    /// The priority of a task, `Urgent` added last.
    #[derive(Debug, EnumSetType, rupa::EnumValue)]
    #[enum_value(name = "priority", rename_all = "lowercase")]
    pub enum Priority {
        /// Now.
        Urgent = 2,
        /// Some day.
        Low = 0,
        /// Soon.
        High = 1,
    }

    /// A row of `tickets`.
    #[derive(Debug, rupa::Entity)]
    #[entity(table = "tickets", insert)]
    pub struct Ticket {
        /// Primary key, assigned by the database.
        #[id(generated)]
        pub id: i64,
        /// Where it stands.
        pub status: Status,
        /// Where it stood.
        pub seen: EnumSet<Status>,
    }

    /// A row of `tasks`.
    #[derive(Debug, rupa::Entity)]
    #[entity(table = "tasks", insert)]
    pub struct Task {
        /// Primary key, assigned by the database.
        #[id(generated)]
        pub id: i64,
        /// The priorities it had.
        pub seen: EnumSet<Priority>,
    }
}

/// The generated source of `stream`, without its header, which names it.
macro_rules! generated {
    ($stream:literal) => {
        include_str!(concat!(env!("OUT_DIR"), "/rupa-schema/", $stream, ".rs"))
            .split_once('\n')
            .expect("a header line")
            .1
    };
}

/// SQLite keeps no comment, so only the migrations tell the `--` lines.
#[test]
fn sql_migrations_give_the_same_types_with_and_without_a_database() {
    let directory = generated!("sql_directory");
    let without_comments = [
        "    #[doc = \" As on the cover\\\\.\"]\n    #[doc = \"\"]\n",
        "#[doc = \" One row per \\\\<edition\\\\>\\\\.\"]\n#[doc = \"\"]\n",
    ]
    .iter()
    .fold(directory.to_owned(), |source, comment| {
        assert!(source.contains(comment), "no {comment:?} in:\n{source}");

        source.replacen(comment, "", 1)
    });

    assert_eq!(directory, generated!("sql"));
    assert_eq!(without_comments, generated!("sql_database"));
    assert!(directory.contains("pub struct Books {"), "{directory}");
}

#[test]
fn a_database_takes_the_enums_of_the_plans_that_migrated_it() {
    let source = generated!("enums");

    assert_eq!(source, generated!("enums_database"));
    assert_eq!(source.matches("pub enum ").count(), 2, "{source}");
}

#[test]
fn rows_of_an_enum_and_its_set_read_back_equal() {
    let mut db = SqliteExecutor::open_in_memory().expect("in-memory database");
    let row = tickets::Tickets {
        id: 0,
        status: tickets::Status::Done,
        seen: tickets::Status::Open | tickets::Status::Done,
    };

    db.apply(&enums::catalog().expect("valid catalog"))
        .expect("migrations apply");

    let saved = insert::<tickets::Tickets>()
        .values(&row)
        .returning_one()
        .execute(&db)
        .expect("insert");
    let read = get::<tickets::Tickets>(&saved.id)
        .execute(&db)
        .expect("get");

    assert_eq!(
        read,
        Some(tickets::Tickets {
            id: saved.id,
            ..row
        })
    );
}

/// The bits come from the discriminants a plan's enum has (`Status`), and from
/// the order the covered migrations added the labels in (`Priority`).
#[test]
fn sets_the_application_wrote_read_back_as_the_same_labels() {
    let mut db = SqliteExecutor::open_in_memory().expect("in-memory database");
    let ticket = application::Ticket {
        id: 0,
        status: application::Status::Open,
        seen: application::Status::Open.into(),
    };
    let task = application::Task {
        id: 0,
        seen: application::Priority::Urgent.into(),
    };

    db.apply(&enums::catalog().expect("valid catalog"))
        .expect("migrations apply");

    let ticket = insert::<application::Ticket>()
        .values(&ticket)
        .returning_one()
        .execute(&db)
        .expect("insert the ticket");
    let task = insert::<application::Task>()
        .values(&task)
        .returning_one()
        .execute(&db)
        .expect("insert the task");
    let read_ticket = get::<tickets::Tickets>(&ticket.id)
        .execute(&db)
        .expect("get the ticket")
        .expect("the ticket");
    let read_task = get::<tickets::Tasks>(&task.id)
        .execute(&db)
        .expect("get the task")
        .expect("the task");

    assert_eq!(read_ticket.status, tickets::Status::Open);
    assert_eq!(read_ticket.seen, tickets::Status::Open);
    assert_eq!(read_task.seen, tickets::Priority::Urgent);
}

/// The header of the scripted migration holds through `Planned` and the
/// generated catalog.
#[test]
fn a_generated_catalog_keeps_what_each_header_says() {
    let catalog = primary::catalog().expect("valid catalog");
    let skipped: Vec<String> = catalog
        .entries()
        .filter(|entry| entry.schema_effect == SchemaEffect::None)
        .map(|entry| entry.version.to_string())
        .collect();

    assert_eq!(skipped, ["2"]);
}
