//! Migrations the schema generator tests run before they generate.
//!
//! `primary` mixes SQL, scripted and planned migrations and runs on SQLite
//! in the build script. `portable` holds planned migrations only, which
//! every engine can run, for the container tests. `sql` holds SQL only and
//! `enums` a plan that creates an enum, for generating from the migrations.

#![warn(missing_docs)]

use rupa::VarChar;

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

/// The state of a [`Ticket`] of the `enums` stream.
#[derive(Debug, Clone, Copy, PartialEq, rupa::EnumValue)]
#[enum_value(name = "status", rename_all = "lowercase")]
pub enum Status {
    /// Not dealt with.
    Open,
    /// Dealt with.
    Done,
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

/// The `enums` stream: a plan that creates an enum.
pub mod enums {
    rupa::migrate::include_migrations!("enums");
}
