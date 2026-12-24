//! Explicit migration catalogs, history and execution, independent of drivers.
//!
//! Execution comes in two modes with identical names, selected by import:
//! `sync` (feature `sync`) and `asynchronous` (feature `async`). With
//! exactly one mode enabled, its `Session`, `Migration`, `Context`, `Apply`,
//! `Inspect`, `Recover`, `Revert` and `Adopt` are also re-exported here; with
//! both enabled, import them from the mode module to avoid ambiguity.

#![warn(missing_docs)]

mod adoption;
#[cfg(feature = "async")]
pub mod asynchronous;
mod attributes;
mod catalog;
#[cfg(all(feature = "commands", any(feature = "sync", feature = "async")))]
pub mod commands;
mod coverage;
mod database;
mod enums;
mod error;
#[cfg(test)]
mod fixtures;
mod fold;
mod labels;
mod macros;
mod model;
mod options;
mod plan;
#[cfg(feature = "postgres")]
pub mod postgres;
#[cfg(feature = "protocol")]
#[doc(hidden)]
pub mod protocol;
mod quote;
mod recovery;
mod report;
mod route;
#[cfg(any(feature = "sync", feature = "async"))]
mod runner;
mod script;
mod state;
mod status;
#[cfg(feature = "sync")]
pub mod sync;
mod target;
mod unfinished;
mod version;
mod warning;

pub use adoption::{AdoptReport, Adoption, AdoptionError};
pub use attributes::{AttributeTarget, EntityAttributes};
pub use catalog::{
    CHECKSUM_FORMAT, Catalog, CatalogEntry, Checksum, Covered, LoweringPanicked, ValidationError,
};
pub use coverage::{Coverage, CoverageMember, CoverageSource};
#[cfg(all(feature = "schema", any(feature = "sync", feature = "async")))]
pub use database::read::ReadError;
#[cfg(all(feature = "schema", any(feature = "sync", feature = "async")))]
#[doc(hidden)]
pub use database::read::postgres_statements;
pub use database::{
    DatabaseColumn, DatabaseColumnType, DatabaseForeignKey, DatabaseIndex, DatabaseIndexPart,
    DatabaseObject, DatabaseReferentialAction, DatabaseSchema, DatabaseTable, DatabaseType,
    DatabaseTypeKind, DatabaseUnique, ObjectKind, Supplied,
};
pub use enums::{EnumChange, EnumColumn, EnumColumnError, EnumColumnKind, LabelRename};
pub use error::{Error, HistoryEntry, Provenance};
#[cfg(feature = "schema")]
pub use fold::SyntaxError;
#[doc(hidden)]
pub use fold::{
    BitDoubt, CoveredBody, DeclaredAttributes, DeclaredColumn, DeclaredEnum, DeclaredForm,
    DeclaredItem, DeclaredLabel, Followed, UnnamedSet,
};
pub use fold::{FoldError, FoldErrorKind, Folder, PlanSource, SchemaObject, SqlStatement};
pub use model::{
    ArtifactInput, Metadata, MigrationInfo, MigrationKind, Operation, Planned, PlannedMigration,
    Policy, Reversal, SchemaEffect,
};
pub use options::{ApplyOptions, Init, Order, RevertTarget};
pub use plan::Plan;
pub use recovery::{Recovery, RecoveryAction, RecoveryError};
pub use report::{ApplyReport, RevertReport, RunError};
pub use rupa_core::schema;

/// The core crate, for `__session!` output. Not public API.
#[doc(hidden)]
pub use rupa_core as __core;
pub use script::{ScriptError, ScriptRule, split_script, validate_script};
pub use state::StateError;
pub use status::{
    ApplyPlan, Attempt, Blocker, Classification, Direction, Exclusion, Execution, Inspection,
    Journal, Records, RevertPlan, Status, Step, Undo,
};
pub use target::{Engine, Target};
pub use unfinished::Unfinished;
pub use version::{Version, VersionError, VersionScheme};
pub use warning::Warning;

/// The mode's method traits, anonymously, when exactly one mode is enabled:
/// `catalog.apply(connection)` and session calls then need no import.
pub mod prelude {
    #[cfg(all(feature = "async", not(feature = "sync")))]
    pub use crate::asynchronous::{
        Adopt as _, Apply as _, Inspect as _, Recover as _, Revert as _, Session as _,
    };
    #[cfg(all(feature = "sync", not(feature = "async")))]
    pub use crate::sync::{
        Adopt as _, Apply as _, Inspect as _, Recover as _, Revert as _, Session as _,
    };
}

#[cfg(all(feature = "schema", feature = "async", not(feature = "sync")))]
pub use asynchronous::read_schema;
#[cfg(all(feature = "async", not(feature = "sync")))]
pub use asynchronous::{Adopt, Apply, Context, Inspect, Migration, Recover, Revert, Session};
#[cfg(all(feature = "schema", feature = "sync", not(feature = "async")))]
pub use sync::read_schema;
#[cfg(all(feature = "sync", not(feature = "async")))]
pub use sync::{Adopt, Apply, Context, Inspect, Migration, Recover, Revert, Session};
