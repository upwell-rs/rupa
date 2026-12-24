//! Migrations the schema generator tests run before they generate.
//!
//! `primary` mixes SQL, scripted and planned migrations and runs on SQLite
//! in the build script. `portable` holds planned migrations only, which
//! every engine can run, for the container tests.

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

/// The `primary` stream: SQL, scripted and planned migrations.
pub mod primary {
    rupa::migrate::include_migrations!("primary");
}

/// The `portable` stream: planned migrations only.
pub mod portable {
    rupa::migrate::include_migrations!("portable");
}
