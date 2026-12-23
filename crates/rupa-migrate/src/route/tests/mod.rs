//! Tests of the route.

use rupa_core::custom::{CustomType, TypeName};
use rupa_core::ir::TableRef;
use rupa_core::schema::{
    ColumnDef, ColumnType, SchemaOp, Table, TypeChange, TypeKind, TypeRef, ValuePosition,
};

use super::*;
use crate::fixtures::{Fixture, metadata};
use crate::{
    ApplyOptions, Checksum, CoverageMember, Exclusion, Inspection, Journal, Metadata,
    MigrationInfo, MigrationKind, Planned, Provenance, VersionScheme,
};

mod reach;
#[cfg(feature = "schema")]
mod scripts;
#[cfg(feature = "schema")]
mod squashed;
mod steps;

const PORTABLE: [DialectId; 2] = [DialectId::MySql, DialectId::Sqlite];

const STATUS: TypeRef = TypeRef::named("status");

static FIRST: CustomType = status(&["new", "paid"]);

static LATER: CustomType = status(&["draft", "new", "it's settled"]);

const fn status(labels: &'static [&'static str]) -> CustomType {
    CustomType::enumeration(labels).named(TypeName::new(None, "status", r#""status""#))
}

fn orders(ty: &'static CustomType) -> Plan {
    Plan::new()
        .create_type(ty)
        .create_table(table("orders", ty))
}

fn table(name: &'static str, ty: &'static CustomType) -> Table {
    Table::named(name).column(ColumnDef::new("status", ColumnType::Custom(ty)))
}

fn renamed(from: &'static str, to: &'static str) -> Plan {
    Plan::new().alter_type(STATUS, TypeChange::RenameValue { from, to })
}

/// The plan of migration 4.
fn add_invoices() -> Plan {
    Plan::new()
        .create_table(table("invoices", &FIRST))
        .rename_table(TableRef::new("orders"), "sales")
}

/// The plan of migration 5.
fn open_drafts() -> Plan {
    renamed("draft", "open")
}

/// Migrations that create an enum and a table of it, then change the enum
/// and move the table, and a snapshot of the first three.
fn migrations() -> Vec<Planned<Fixture>> {
    let plans: [fn() -> Plan; 5] = [
        || orders(&FIRST),
        || {
            Plan::new().alter_type(
                STATUS,
                TypeChange::AddValue {
                    value: "draft",
                    position: ValuePosition::Before("new"),
                },
            )
        },
        || renamed("paid", "it's settled"),
        add_invoices,
        open_drafts,
    ];
    let snapshot = Fixture::new(metadata("3", MigrationKind::Snapshot), || orders(&LATER));

    ["1", "2", "3", "4", "5"]
        .into_iter()
        .zip(plans)
        .map(|(version, plan)| Fixture::new(metadata(version, MigrationKind::Incremental), plan))
        .chain([snapshot])
        .map(Fixture::planned)
        .collect()
}

fn catalog<M: MigrationInfo>(migrations: &[M]) -> Catalog<'_, M> {
    Catalog::new("primary", VersionScheme::Numbered, migrations).expect("a valid catalog")
}

/// History of `versions`, installed in that order.
fn history(versions: &[&str]) -> Vec<HistoryEntry> {
    versions
        .iter()
        .zip(1..)
        .map(|(version, installation_rank)| HistoryEntry {
            installation_rank,
            version: (*version).to_owned(),
            checksum: Checksum::from_bytes([0; 32]),
            provenance: Provenance::Executed,
        })
        .collect()
}

/// Coverage through `3` by `source`.
fn covered(source: CoverageSource) -> Coverage {
    Coverage {
        boundary: "3".to_owned(),
        source,
        members: ["1", "2", "3"]
            .map(|version| CoverageMember {
                version: version.to_owned(),
                checksum: Checksum::from_bytes([0; 32]),
            })
            .to_vec(),
    }
}

fn snapshot_source() -> CoverageSource {
    CoverageSource::Snapshot {
        installation_rank: 1,
        checksum: Checksum::from_bytes([0; 32]),
        provenance: Provenance::Executed,
    }
}

/// What the incrementals `versions` send after `route`.
fn sent<M>(
    catalog: &Catalog<'_, M>,
    mut route: Route,
    versions: &[&str],
    dialect: DialectId,
) -> Vec<Execution> {
    catalog
        .incrementals()
        .filter(|entry| versions.contains(&entry.version.to_string().as_str()))
        .map(|entry| {
            route
                .execution(entry.version, entry.plan.as_ref(), 0, dialect)
                .expect("the plans render")
                .0
        })
        .collect()
}

fn version(value: &str) -> Version {
    VersionScheme::Numbered.parse(value).expect("a version")
}
