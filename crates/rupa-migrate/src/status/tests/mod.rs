//! Tests of the status report: planning, blockers and revert.

mod classify;
mod coverage;
mod plan;
mod revert;
mod support;
mod unfinished;

use rupa_core::DialectId;

use super::*;
use crate::{
    ApplyOptions, ArtifactInput, Engine, Metadata, MigrationInfo, MigrationKind, Order, Plan,
    Planned, PlannedMigration, Provenance, Reversal, ValidationError, VersionScheme,
};
use support::{
    Entry, Scripted, attempt, catalog, imperative, inspection, installed, journal, managed,
    metadata, pending, planned, reversible, snapshot, undone, version,
};
