//! Migrations the schema generator tests run before they generate.
//!
//! `primary` mixes SQL, scripted and planned migrations and runs on SQLite
//! in the build script. `portable` holds planned migrations only, which
//! every engine can run, for the container tests. `sql` holds SQL only and
//! `enums` plans that create and change enums, and a snapshot of them, for
//! generating from the migrations. `steps`, `unique` and `composite` hold
//! `schema_change!` migrations that together take every step.

#![warn(missing_docs)]

mod changes;

pub use changes::{SETS, Under, under};

use rupa::core::custom::{CustomType, TypeName};
use rupa::migrate::schema::{ColumnDef, ColumnType, Table};
use rupa::{EnumValue as _, VarChar};

/// A note, created by SQL; the planned migrations refer to its table.
#[derive(Debug, rupa::Entity)]
#[entity(table = "notes")]
pub struct Note {
    /// Primary key.
    #[id]
    pub id: i64,
}

/// A measurement of a note, created from this entity by a planned migration.
#[derive(Debug, rupa::Entity)]
#[entity(table = "readings")]
pub struct Reading {
    /// Primary key, assigned by the database.
    #[id(generated)]
    pub id: i64,
    /// The measured note.
    #[column(references = Note)]
    pub note_id: i64,
    /// The measured value.
    pub value: f64,
    /// Whether the measurement was accepted.
    pub accepted: bool,
    /// A remark, if any.
    pub remark: Option<String>,
}

/// An account of the `portable` stream.
#[derive(Debug, rupa::Entity)]
#[entity(table = "accounts")]
pub struct Account {
    /// Primary key, assigned by the database.
    #[id(generated)]
    pub id: i64,
    /// The display name.
    pub name: VarChar<80>,
    /// Whether the account is active.
    pub active: bool,
    /// A score, once there is one.
    pub score: Option<f64>,
    /// An avatar.
    pub avatar: Option<Vec<u8>>,
}

/// A login of an [`Account`] of the `portable` stream.
#[derive(Debug, rupa::Entity)]
#[entity(table = "logins")]
pub struct Login {
    /// Primary key, assigned by the database.
    #[id(generated)]
    pub id: i64,
    /// The account that logged in.
    #[column(references = Account)]
    pub account_id: i64,
    /// Where from.
    pub address: String,
}

/// The state of a [`Ticket`] of the `enums` stream. A set of it keeps the
/// discriminants, which are not the positions of the labels.
#[derive(Debug, Clone, Copy, PartialEq, rupa::EnumValue)]
#[enum_value(name = "status", rename_all = "lowercase")]
pub enum Status {
    /// Not dealt with.
    Open = 1,
    /// Dealt with.
    Done = 0,
}

/// A ticket of the `enums` stream, whose plan adds a set of [`Status`].
#[derive(Debug, rupa::Entity)]
#[entity(table = "tickets")]
pub struct Ticket {
    /// Primary key, assigned by the database.
    #[id(generated)]
    pub id: i64,
    /// Where it stands.
    pub status: Status,
}

/// The type `priority` of `labels`, written by hand, so that it says nothing
/// of the bits of a set of it.
const fn priority(labels: &'static [&'static str]) -> CustomType {
    CustomType::enumeration(labels).named(TypeName::new(None, "priority", r#""priority""#))
}

/// `priority` as the `enums` stream first makes it.
pub static PRIORITY: CustomType = priority(&["low", "high"]);

/// `priority` once `urgent` is added before the others.
pub static LATER_PRIORITY: CustomType = priority(&["urgent", "low", "high"]);

/// The tickets, with a set of [`Status`].
pub fn tickets() -> Table {
    static SEEN: CustomType = CustomType::set(Status::TYPE);

    let mut tickets = Table::of::<Ticket>();

    tickets
        .columns
        .push(ColumnDef::new("seen", ColumnType::Custom(&SEEN)));

    tickets
}

/// The tasks, each with a set of `priority`, given as `seen`.
pub fn tasks(seen: &'static CustomType) -> Table {
    Table::named("tasks")
        .column(ColumnDef::new("id", ColumnType::BigInt).identity())
        .column(ColumnDef::new("seen", ColumnType::Custom(seen)))
        .primary_key(["id"])
}

/// The `primary` stream: SQL, scripted and planned migrations.
pub mod primary {
    rupa::migrate::include_migrations!("primary");
}

/// The `portable` stream: planned migrations only.
pub mod portable {
    rupa::migrate::include_migrations!("portable");
}

/// The `sql` stream: SQL migrations only.
pub mod sql {
    rupa::migrate::include_migrations!("sql");
}

/// The `enums` stream: plans that create and change enums.
pub mod enums {
    rupa::migrate::include_migrations!("enums");
}

/// The `steps` stream: every step each engine takes.
pub mod steps {
    rupa::migrate::include_migrations!("steps");
}

/// The `unique` stream: what SQLite can't add to a table.
pub mod unique {
    rupa::migrate::include_migrations!("unique");
}

/// The `composite` stream: what only PostgreSQL has.
pub mod composite {
    rupa::migrate::include_migrations!("composite");
}
