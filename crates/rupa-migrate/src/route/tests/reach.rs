//! Which columns the route knows of when not every migration has a plan.

use super::*;

/// A migration with a plan, or without one, as a script file or an
/// imperative body has none.
pub(super) enum Body {
    Planned(Planned<Fixture>),
    Opaque(&'static Metadata),
}

impl MigrationInfo for Body {
    fn info(&self) -> &'static Metadata {
        match self {
            Self::Planned(planned) => planned.info(),
            Self::Opaque(metadata) => metadata,
        }
    }

    fn planned(&self) -> Option<Plan> {
        match self {
            Self::Planned(planned) => planned.planned(),
            Self::Opaque(_) => None,
        }
    }
}

/// [`migrations`] with `snapshot` in place of theirs.
pub(super) fn covered_by(snapshot: Body) -> Vec<Body> {
    migrations()
        .into_iter()
        .filter(|own| own.info().kind == MigrationKind::Incremental)
        .map(Body::Planned)
        .chain([snapshot])
        .collect()
}

pub(super) fn opaque(version: &'static str, kind: MigrationKind) -> Body {
    Body::Opaque(metadata(version, kind))
}

/// An incremental with `plan`.
pub(super) fn incremental(version: &'static str, plan: fn() -> Plan) -> Body {
    Body::Planned(Fixture::new(metadata(version, MigrationKind::Incremental), plan).planned())
}

/// Snapshots at `3` whose own body doesn't tell all of what it makes.
fn unreadable_snapshots() -> [Body; 2] {
    let mixed = Fixture::new(metadata("3", MigrationKind::Snapshot), || {
        Plan::new()
            .create_type(&LATER)
            .sql("CREATE TABLE orders AS SELECT 'new' AS status")
    });

    [
        opaque("3", MigrationKind::Snapshot),
        Body::Planned(mixed.planned()),
    ]
}

/// A plan whose step touches no enum.
fn create_markers() -> Plan {
    Plan::new().create_table(Table::named("markers").column(ColumnDef::new("id", ColumnType::Int)))
}

/// What the incremental `of` is warned of after `route`.
pub(super) fn warned<M>(
    catalog: &Catalog<'_, M>,
    mut route: Route,
    of: &str,
    dialect: DialectId,
) -> Vec<Warning> {
    let entry = catalog
        .incrementals()
        .find(|entry| entry.version == version(of))
        .expect("the migration");

    route
        .execution(entry.version, entry.plan.as_ref(), 0, dialect)
        .expect("the plans render")
        .1
}

/// The plan of an apply on a target that ran nothing.
pub(super) fn fresh_plan<'c, M>(
    catalog: &'c Catalog<'_, M>,
    dialect: DialectId,
) -> crate::ApplyPlan<'c> {
    let fresh = Inspection {
        exclusion: Exclusion::Free,
        journal: Journal::Fresh,
    };

    catalog
        .plan_for(catalog.classify(fresh, dialect), &ApplyOptions::DEFAULT)
        .expect("the plans render")
}

#[test]
fn a_snapshot_that_doesnt_tell_what_it_makes_stands_for_what_it_covers() {
    let planned = migrations();
    let planned = catalog(&planned);

    for snapshot in unreadable_snapshots() {
        let migrations = covered_by(snapshot);
        let catalog = catalog(&migrations);

        for engine in [Engine::MySql, Engine::Sqlite] {
            let dialect = engine.dialect();
            let expected = sent(
                &planned,
                planned.route(&history(&["1", "2", "3"]), None, dialect),
                &["4", "5"],
                dialect,
            );
            let route = catalog.route(&[], Some(&covered(snapshot_source())), dialect);
            let plan = fresh_plan(&catalog, dialect);
            let steps: Vec<_> = plan
                .steps
                .into_iter()
                .skip(1)
                .map(|step| step.execution)
                .collect();

            assert_eq!(
                sent(&catalog, route, &["4", "5"], dialect),
                expected,
                "{dialect:?}"
            );
            assert_eq!(steps, expected, "in the run of the snapshot on {dialect:?}");
            assert_eq!(plan.warnings, [], "{dialect:?}");
            assert_eq!(catalog.warnings(engine), []);
        }
    }
}

#[test]
fn an_enum_whose_columns_no_plan_tells_of_is_warned_of() {
    let expected = |dialect| {
        [Warning::UnknownEnumColumns {
            version: version("5"),
            dialect,
            ty: STATUS,
        }]
    };
    let migrations: [Vec<Body>; 3] = [
        vec![
            incremental("3", || renamed("paid", "it's settled")),
            opaque("3", MigrationKind::Snapshot),
            incremental("4", || Plan::new().create_table(table("invoices", &LATER))),
            incremental("5", open_drafts),
        ],
        vec![
            opaque("1", MigrationKind::Incremental),
            incremental("5", open_drafts),
        ],
        vec![
            incremental("1", || {
                Plan::new()
                    .create_type(&LATER)
                    .sql("CREATE TABLE orders AS SELECT 'new' AS status")
            }),
            incremental("5", open_drafts),
        ],
    ];

    for (case, migrations) in migrations.iter().enumerate() {
        let catalog = catalog(migrations);

        for engine in [Engine::MySql, Engine::Sqlite] {
            let dialect = engine.dialect();

            assert_eq!(
                fresh_plan(&catalog, dialect).warnings,
                expected(dialect),
                "{case} on {dialect:?}"
            );
            assert_eq!(
                catalog.warnings(engine),
                expected(dialect),
                "{case} on {dialect:?}"
            );
        }

        assert_eq!(
            fresh_plan(&catalog, DialectId::Postgres).warnings,
            [],
            "PostgreSQL's columns follow the type"
        );
    }
}

#[test]
fn an_imperative_migration_leaves_the_columns_for_later_steps() {
    let mut migrations = covered_by(opaque("3", MigrationKind::Snapshot));

    migrations.truncate(3);
    migrations.extend([
        opaque("4", MigrationKind::Incremental),
        incremental("5", open_drafts),
    ]);

    let catalog = catalog(&migrations);

    for dialect in PORTABLE {
        let last = |ran: &[&str], rest: &[&str]| {
            sent(
                &catalog,
                catalog.route(&history(ran), None, dialect),
                rest,
                dialect,
            )
            .pop()
        };
        let direct = last(&["1", "2", "3"], &["5"]);

        assert_eq!(last(&["1", "2", "3", "4"], &["5"]), direct, "{dialect:?}");
        assert_eq!(last(&["1", "2", "3"], &["4", "5"]), direct, "{dialect:?}");
        assert_eq!(fresh_plan(&catalog, dialect).warnings, [], "{dialect:?}");
    }
}

#[test]
fn a_migration_that_ran_warns_no_later_step() {
    let migrations = [
        opaque("1", MigrationKind::Incremental),
        incremental("5", open_drafts),
        incremental("6", create_markers),
    ];
    let catalog = catalog(&migrations);

    for dialect in PORTABLE {
        let route = catalog.route(&history(&["1", "5"]), None, dialect);

        assert_eq!(warned(&catalog, route, "6", dialect), [], "{dialect:?}");
    }
}

#[test]
fn a_snapshot_that_ran_warns_no_later_step() {
    let migrations = [
        opaque("1", MigrationKind::Incremental),
        Body::Planned(Fixture::new(metadata("3", MigrationKind::Snapshot), open_drafts).planned()),
        incremental("6", create_markers),
    ];
    let catalog = catalog(&migrations);

    for dialect in PORTABLE {
        let route = catalog.route(&[], Some(&covered(snapshot_source())), dialect);

        assert_eq!(warned(&catalog, route, "6", dialect), [], "{dialect:?}");
    }
}

#[test]
fn a_step_is_warned_of_its_own_enum_and_not_of_one_that_ran() {
    let migrations = [
        opaque("1", MigrationKind::Incremental),
        incremental("5", open_drafts),
        incremental("6", || {
            Plan::new().alter_type(
                TypeRef::named("mood"),
                TypeChange::RenameValue {
                    from: "calm",
                    to: "quiet",
                },
            )
        }),
    ];
    let catalog = catalog(&migrations);

    for dialect in PORTABLE {
        let route = catalog.route(&history(&["1", "5"]), None, dialect);

        assert_eq!(
            warned(&catalog, route, "6", dialect),
            [Warning::UnknownEnumColumns {
                version: version("6"),
                dialect,
                ty: TypeRef::named("mood"),
            }],
            "{dialect:?}"
        );
    }
}
