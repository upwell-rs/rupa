//! Tests of the route.

use rupa_core::custom::{CustomType, TypeName};
use rupa_core::ir::TableRef;
use rupa_core::schema::{
    ColumnDef, ColumnType, Table, TypeChange, TypeKind, TypeRef, ValuePosition,
};

use super::*;
use crate::fixtures::{Fixture, metadata};
use crate::{
    ApplyOptions, Checksum, CoverageMember, Exclusion, Inspection, Journal, Metadata,
    MigrationInfo, MigrationKind, Planned, Provenance, VersionScheme,
};

mod reach;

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
                .execution(entry.version, entry.plan.as_ref(), dialect)
                .expect("the plans render")
                .0
        })
        .collect()
}

#[test]
fn a_step_sends_the_same_however_the_target_got_there() {
    let migrations = migrations();
    let catalog = catalog(&migrations);
    let all = ["1", "2", "3", "4", "5"];

    for dialect in PORTABLE {
        let fresh = sent(&catalog, catalog.route(&[], None, dialect), &all, dialect);

        for ran in 1..all.len() {
            let route = catalog.route(&history(&all[..ran]), None, dialect);

            assert_eq!(
                sent(&catalog, route, &all[ran..], dialect),
                fresh[ran..],
                "{ran} ran on {dialect:?}"
            );
        }

        for source in [snapshot_source(), CoverageSource::Adoption { id: 1 }] {
            let coverage = covered(source);

            for (installed, rest) in [(&[][..], &all[3..]), (&["4"], &all[4..])] {
                let route = catalog.route(&history(installed), Some(&coverage), dialect);

                assert_eq!(
                    sent(&catalog, route, rest, dialect),
                    fresh[all.len() - rest.len()..],
                    "{:?}, then {installed:?} on {dialect:?}",
                    coverage.source
                );
            }
        }
    }
}

#[test]
fn the_steps_show_the_labels_and_columns_the_plans_left() {
    let migrations = migrations();
    let catalog = catalog(&migrations);
    let scripts = |dialect, versions: &[&str]| -> Vec<String> {
        sent(
            &catalog,
            catalog.route(&[], None, dialect),
            versions,
            dialect,
        )
        .into_iter()
        .flat_map(|execution| match execution {
            Execution::Static(scripts) | Execution::Partial(scripts) => scripts,
            Execution::Opaque => panic!("the plans are known"),
        })
        .collect()
    };
    let all = ["1", "2", "3", "4", "5"];
    let mysql = scripts(DialectId::MySql, &all);
    let sqlite = scripts(DialectId::Sqlite, &all);

    assert_eq!(mysql[0], "", "the type itself");
    assert_eq!(
        mysql[2],
        "ALTER TABLE `orders` MODIFY COLUMN `status` enum('draft','new','paid') ..."
    );
    assert_eq!(
        mysql[3].lines().nth(1),
        Some("UPDATE `orders` SET `status` = 'it''s settled' WHERE `status` = 'paid';")
    );
    assert!(
        mysql[4].contains("ENUM('draft', 'new', 'it''s settled')"),
        "a new table takes the labels as they are: {}",
        mysql[4]
    );
    assert!(mysql[6].contains("`sales`") && mysql[6].contains("`invoices`"));
    assert_eq!(sqlite[2], "", "a new label changes nothing");
    assert_eq!(
        sqlite[3],
        r#"UPDATE "orders" SET "status" = 'it''s settled' WHERE "status" = 'paid'"#
    );
}

#[test]
fn a_checksum_ignores_the_migrations_before_it() {
    let migrations = migrations();
    let catalog = catalog(&migrations);
    let alone = [
        Fixture::new(metadata("1", MigrationKind::Incremental), || orders(&LATER)).planned(),
        Fixture::new(metadata("4", MigrationKind::Incremental), add_invoices).planned(),
        Fixture::new(metadata("5", MigrationKind::Incremental), open_drafts).planned(),
    ];
    let alone = Catalog::new("primary", VersionScheme::Numbered, &alone).expect("a valid catalog");

    for dialect in PORTABLE {
        let checksums = |catalog: &Catalog<'_, Planned<Fixture>>| -> Vec<_> {
            catalog
                .incrementals()
                .filter(|entry| ["4", "5"].contains(&entry.version.to_string().as_str()))
                .map(|entry| entry.checksum_for(dialect))
                .collect()
        };

        assert_eq!(checksums(&catalog), checksums(&alone), "{dialect:?}");
    }
}

#[test]
fn a_contradiction_the_check_let_through_loses_no_column() {
    let mut route = Route::of([], DialectId::MySql);
    let context = route.0.as_mut().expect("MySQL has no enum types");

    for plan in [
        orders(&FIRST),
        Plan::new().create_table(table("orders", &FIRST)),
        Plan::new().drop_type(STATUS, TypeKind::Composite),
    ] {
        context.follow_body(&(), Some(&plan));
    }

    let (sent, _) = route
        .execution(
            version("9"),
            Some(&renamed("new", "open")),
            DialectId::MySql,
        )
        .expect("the plans render");

    assert!(
        matches!(&sent, Execution::Partial(scripts) if scripts[0].contains("UPDATE `orders`")),
        "{sent:?}"
    );
}

fn version(value: &str) -> Version {
    VersionScheme::Numbered.parse(value).expect("a version")
}
