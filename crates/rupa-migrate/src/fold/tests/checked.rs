//! Migrations of plans, and what the check of their catalog makes of them.

use rupa_core::dialect::DialectId;

use crate::fixtures::{Fixture, metadata};
use crate::{
    Catalog, Engine, MigrationKind, Plan, Planned, Policy, ValidationError, VersionScheme, Warning,
};

/// Incremental `version` running `up`, undone by `down`.
pub(super) fn up(
    version: &'static str,
    up: fn() -> Plan,
    down: Option<fn() -> Plan>,
) -> Planned<Fixture> {
    let step = Fixture::new(metadata(version, MigrationKind::Incremental), up);

    match down {
        Some(down) => step.down(down).planned(),
        None => step.planned(),
    }
}

/// A snapshot at `version` that creates what `up` does.
pub(super) fn snapshot(version: &'static str, up: fn() -> Plan) -> Planned<Fixture> {
    Fixture::new(metadata(version, MigrationKind::Snapshot), up).planned()
}

pub(super) fn catalog(steps: &[Planned<Fixture>]) -> Catalog<'_, Planned<Fixture>> {
    Catalog::new("primary", VersionScheme::Numbered, steps).expect("valid catalog")
}

/// The catalog check of `steps` on `dialect`, as `apply`, `plan` and
/// `validate` run it before they touch a target.
pub(super) fn check(steps: &[Planned<Fixture>], dialect: DialectId) -> Result<(), ValidationError> {
    catalog(steps).check(dialect, &[Policy::TransactionalRequired])
}

/// The names `steps` use that no migration creates, by version.
pub(super) fn unknown(steps: &[Planned<Fixture>]) -> Vec<(String, String)> {
    catalog(steps)
        .warnings(Engine::Postgres)
        .into_iter()
        .map(|warning| match warning {
            Warning::UnknownName { version, object } => (version.to_string(), object.to_string()),
            other => panic!("an unknown name: {other}"),
        })
        .collect()
}
