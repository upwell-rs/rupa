use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};

use rupa_core::DslError;
use rupa_core::ir::{DslCall, DslFnDef, ExprNode};
use rupa_core::{Dialect, DialectId};

use super::expressions::{call, column, filtered, on};
use super::plans::{assert_distinct_digests, plan_digest, planless};
use super::*;
use crate::{ApplyOptions, Exclusion, Execution, Inspection, Journal};

const DIALECTS: [DialectId; 3] = [DialectId::Postgres, DialectId::MySql, DialectId::Sqlite];

fn plain(_: &dyn Dialect, mut args: Vec<ExprNode>) -> Result<ExprNode, DslError> {
    Ok(ExprNode::Call("lower", vec![args.remove(0)]))
}

fn trimmed(_: &dyn Dialect, mut args: Vec<ExprNode>) -> Result<ExprNode, DslError> {
    Ok(ExprNode::Call(
        "lower",
        vec![ExprNode::Call("trim", vec![args.remove(0)])],
    ))
}

fn without_sqlite(dialect: &dyn Dialect, args: Vec<ExprNode>) -> Result<ExprNode, DslError> {
    match dialect.id() {
        DialectId::Sqlite => Err(DslError::unsupported("fold", dialect.id())),
        _ => plain(dialect, args),
    }
}

fn without_sqlite_reworded(
    dialect: &dyn Dialect,
    args: Vec<ExprNode>,
) -> Result<ExprNode, DslError> {
    match dialect.id() {
        DialectId::Sqlite => Err(DslError::Other("a different explanation".into())),
        _ => plain(dialect, args),
    }
}

fn trimmed_on_sqlite(dialect: &dyn Dialect, args: Vec<ExprNode>) -> Result<ExprNode, DslError> {
    match dialect.id() {
        DialectId::Sqlite => trimmed(dialect, args),
        _ => plain(dialect, args),
    }
}

fn trimmed_on_postgres(dialect: &dyn Dialect, args: Vec<ExprNode>) -> Result<ExprNode, DslError> {
    match dialect.id() {
        DialectId::Postgres => trimmed(dialect, args),
        _ => plain(dialect, args),
    }
}

fn panicking_on_sqlite(dialect: &dyn Dialect, args: Vec<ExprNode>) -> Result<ExprNode, DslError> {
    match dialect.id() {
        DialectId::Sqlite => panic!("a broken SQLite lowering"),
        _ => plain(dialect, args),
    }
}

/// How often [`counted`] ran.
static LOWERINGS: AtomicUsize = AtomicUsize::new(0);

fn counted(dialect: &dyn Dialect, args: Vec<ExprNode>) -> Result<ExprNode, DslError> {
    LOWERINGS.fetch_add(1, Ordering::SeqCst);

    plain(dialect, args)
}

/// How often [`counted_panic`] ran.
static PANICS: AtomicUsize = AtomicUsize::new(0);

fn counted_panic(_: &dyn Dialect, _: Vec<ExprNode>) -> Result<ExprNode, DslError> {
    PANICS.fetch_add(1, Ordering::SeqCst);

    panic!("a broken lowering")
}

fn nested(dialect: &dyn Dialect, args: Vec<ExprNode>) -> Result<ExprNode, DslError> {
    Ok(ExprNode::Dsl(DslCall {
        def: &TRIMMING,
        args: vec![plain(dialect, args)?],
    }))
}

static FOLD: DslFnDef = DslFnDef {
    name: "fold",
    lower: plain,
    eval: None,
};
static FOLD_TRIMMED: DslFnDef = DslFnDef {
    name: "fold",
    lower: trimmed,
    eval: None,
};
static RENAMED: DslFnDef = DslFnDef {
    name: "renamed",
    lower: plain,
    eval: None,
};
static NO_SQLITE: DslFnDef = DslFnDef {
    name: "fold",
    lower: without_sqlite,
    eval: None,
};
static NO_SQLITE_REWORDED: DslFnDef = DslFnDef {
    name: "fold",
    lower: without_sqlite_reworded,
    eval: None,
};
static SQLITE_TRIMMED: DslFnDef = DslFnDef {
    name: "fold",
    lower: trimmed_on_sqlite,
    eval: None,
};
static POSTGRES_TRIMMED: DslFnDef = DslFnDef {
    name: "fold",
    lower: trimmed_on_postgres,
    eval: None,
};
static SQLITE_PANICS: DslFnDef = DslFnDef {
    name: "fold",
    lower: panicking_on_sqlite,
    eval: None,
};
static COUNTED: DslFnDef = DslFnDef {
    name: "fold",
    lower: counted,
    eval: None,
};
static COUNTED_PANIC: DslFnDef = DslFnDef {
    name: "fold",
    lower: counted_panic,
    eval: None,
};
static TRIMMING: DslFnDef = DslFnDef {
    name: "trimming",
    lower: trimmed,
    eval: None,
};
static NESTED: DslFnDef = DslFnDef {
    name: "nested",
    lower: nested,
    eval: None,
};

fn dsl(def: &'static DslFnDef) -> ExprNode {
    ExprNode::Dsl(DslCall {
        def,
        args: vec![column("title")],
    })
}

fn indexed(def: &'static DslFnDef) -> Plan {
    Plan::new().create_index(on(dsl(def)))
}

/// The checksum on `dialect` of the only entry of a catalog of `plan`.
fn digest_on(plan: fn() -> Plan, dialect: DialectId) -> Checksum {
    let migrations = [Planned(Fixed(planless(), plan))];
    let catalog =
        Catalog::new("primary", VersionScheme::Numbered, &migrations).expect("valid catalog");

    catalog.entries[0].checksum_for(dialect)
}

#[test]
fn a_changed_lowering_changes_the_checksum() {
    let variants: [fn() -> Plan; 3] = [
        || indexed(&FOLD),
        || indexed(&FOLD_TRIMMED),
        || Plan::new().create_index(on(call("lower", column("title")))),
    ];

    assert_distinct_digests(&variants, "the lowering is what the index renders as");
}

#[test]
fn same_named_functions_with_different_lowerings_differ() {
    assert_ne!(
        plan_digest(|| indexed(&FOLD)),
        plan_digest(|| indexed(&FOLD_TRIMMED))
    );
}

#[test]
fn a_functions_name_is_not_its_identity() {
    assert_eq!(
        plan_digest(|| indexed(&FOLD)),
        plan_digest(|| indexed(&RENAMED))
    );
}

#[test]
fn a_dialect_without_a_lowering_is_encoded_distinctly() {
    assert_ne!(
        digest_on(|| indexed(&FOLD), DialectId::Sqlite),
        digest_on(|| indexed(&NO_SQLITE), DialectId::Sqlite),
        "a missing lowering is not a lowering"
    );
}

#[test]
fn the_reason_a_lowering_is_missing_is_not_hashed() {
    assert_eq!(
        digest_on(|| indexed(&NO_SQLITE), DialectId::Sqlite),
        digest_on(|| indexed(&NO_SQLITE_REWORDED), DialectId::Sqlite)
    );
}

#[test]
fn calls_in_predicates_and_nested_lowerings_are_encoded_too() {
    let variants: [fn() -> Plan; 3] = [
        || Plan::new().create_index(filtered(dsl(&FOLD))),
        || Plan::new().create_index(filtered(dsl(&FOLD_TRIMMED))),
        || Plan::new().create_index(on(dsl(&NESTED))),
    ];

    assert_distinct_digests(&variants, "every position encodes its lowering");
}

#[test]
fn another_dialects_lowering_never_changes_the_checksum() {
    let unchanged = [DialectId::Postgres, DialectId::MySql];

    for dialect in unchanged {
        assert_eq!(
            digest_on(|| indexed(&FOLD), dialect),
            digest_on(|| indexed(&SQLITE_TRIMMED), dialect),
            "changing SQLite's lowering keeps the checksum on {dialect:?}"
        );
        assert_eq!(
            digest_on(|| indexed(&FOLD), dialect),
            digest_on(|| indexed(&NO_SQLITE), dialect),
            "removing SQLite's lowering keeps the checksum on {dialect:?}"
        );
    }

    assert_ne!(
        digest_on(|| indexed(&FOLD), DialectId::Sqlite),
        digest_on(|| indexed(&SQLITE_TRIMMED), DialectId::Sqlite),
        "changing SQLite's lowering changes the checksum on SQLite"
    );
}

#[test]
fn the_target_dialects_lowering_changes_its_checksum_only() {
    assert_ne!(
        digest_on(|| indexed(&FOLD), DialectId::Postgres),
        digest_on(|| indexed(&POSTGRES_TRIMMED), DialectId::Postgres),
        "changing PostgreSQL's lowering changes the checksum on PostgreSQL"
    );

    for dialect in [DialectId::MySql, DialectId::Sqlite] {
        assert_eq!(
            digest_on(|| indexed(&FOLD), dialect),
            digest_on(|| indexed(&POSTGRES_TRIMMED), dialect),
            "changing PostgreSQL's lowering keeps the checksum on {dialect:?}"
        );
    }
}

#[test]
fn a_plan_renders_for_the_dialect_its_status_and_checksums_name() {
    let migrations = [Planned(Fixed(planless(), || indexed(&POSTGRES_TRIMMED)))];
    let catalog =
        Catalog::new("primary", VersionScheme::Numbered, &migrations).expect("valid catalog");
    let fresh = Inspection {
        exclusion: Exclusion::Free,
        journal: Journal::Fresh,
    };
    let status = catalog.classify(fresh, DialectId::Postgres);
    let expected = Execution::of(catalog.entries[0].plan.as_ref(), DialectId::Postgres)
        .expect("renderable on PostgreSQL");

    let plan = catalog
        .plan_for(status, &ApplyOptions::DEFAULT)
        .expect("a plan");

    assert_eq!(plan.status.dialect, DialectId::Postgres);
    assert_eq!(plan.steps.len(), 1);
    assert_eq!(
        plan.steps[0].execution, expected,
        "a plan's scripts are those of the dialect its status and checksums name"
    );
}

#[test]
fn a_lowering_that_panics_on_an_unused_dialect_is_never_run_for_another() {
    let migrations = [Planned(Fixed(planless(), || indexed(&SQLITE_PANICS)))];

    let catalog = Catalog::new("primary", VersionScheme::Numbered, &migrations)
        .expect("building a catalog lowers nothing");
    let entry = catalog.entries().next().expect("one entry");

    assert!(catalog.validate(Engine::Postgres).is_ok());

    for dialect in [DialectId::Postgres, DialectId::MySql] {
        assert_eq!(
            entry.checksum_for(dialect),
            digest_on(|| indexed(&FOLD), dialect),
            "the broken SQLite lowering is not part of the checksum on {dialect:?}"
        );
    }

    assert!(
        panic::catch_unwind(AssertUnwindSafe(|| entry.checksum_for(DialectId::Sqlite))).is_err(),
        "only SQLite's own checksum runs SQLite's lowering"
    );
}

#[test]
fn a_lowering_that_panics_on_the_target_is_a_typed_error() {
    let migrations = [Planned(Fixed(planless(), || indexed(&SQLITE_PANICS)))];
    let expected = LoweringPanicked {
        version: VersionScheme::Numbered.parse("1").expect("version"),
        dialect: DialectId::Sqlite,
    };

    let catalog = Catalog::new("primary", VersionScheme::Numbered, &migrations)
        .expect("building a catalog lowers nothing");
    let entry = catalog.entries().next().expect("one entry");

    assert_eq!(entry.try_checksum_for(DialectId::Sqlite), Err(expected));
    assert!(
        matches!(
            catalog.validate(Engine::Sqlite),
            Err(ValidationError::Lowering(found)) if found == expected
        ),
        "offline validation reports it before rendering lowers it again"
    );
    assert_eq!(
        entry.try_checksum_for(DialectId::Postgres),
        Ok(digest_on(|| indexed(&FOLD), DialectId::Postgres))
    );
}

#[test]
fn a_panicking_lowering_runs_once_per_dialect() {
    let migrations = [Planned(Fixed(planless(), || indexed(&COUNTED_PANIC)))];

    let catalog =
        Catalog::new("primary", VersionScheme::Numbered, &migrations).expect("valid catalog");
    let entry = catalog.entries().next().expect("one entry");

    assert!(entry.try_checksum_for(DialectId::MySql).is_err());
    assert!(entry.try_checksum_for(DialectId::MySql).is_err());
    assert_eq!(PANICS.load(Ordering::SeqCst), 1, "the failure is kept");
}

#[test]
fn only_an_encoding_reaching_a_dsl_call_depends_on_the_dialect() {
    let migrations = [
        Planned(Fixed(planless(), || {
            Plan::new().create_index(on(call("lower", column("title"))))
        })),
        Planned(Fixed(
            Box::leak(Box::new(Metadata {
                version: "2",
                ..*planless()
            })),
            || indexed(&FOLD),
        )),
    ];

    let catalog =
        Catalog::new("primary", VersionScheme::Numbered, &migrations).expect("valid catalog");
    let [plain, lowered] = [0, 1].map(|index| &catalog.entries[index]);

    assert!(!plain.is_dialect_dependent());
    assert!(
        DIALECTS
            .iter()
            .all(|dialect| plain.checksum_for(*dialect) == plain.checksum_for(DialectId::Postgres)),
        "a plan without DSL calls has one checksum"
    );
    assert!(lowered.is_dialect_dependent());
    assert_eq!(
        lowered.checksum_for(DialectId::Sqlite),
        lowered.checksum_for(DialectId::Sqlite),
        "a computed checksum is stable"
    );
}

/// An artifact at version 1 of `kind`: an incremental indexing with the
/// function, or a snapshot covering it.
struct Covering(&'static DslFnDef, MigrationKind);

impl MigrationInfo for Covering {
    fn info(&self) -> &'static Metadata {
        Box::leak(Box::new(Metadata {
            kind: self.1,
            ..*planless()
        }))
    }

    fn planned(&self) -> Option<Plan> {
        match self.1 {
            MigrationKind::Incremental => Some(indexed(self.0)),
            MigrationKind::Snapshot => Some(Plan::new().sql("CREATE TABLE a (id INTEGER)")),
        }
    }
}

/// Per dialect: the incremental's checksum, the snapshot's, and the
/// snapshot's manifest, of a catalog whose incremental indexes with `def`.
fn covered(def: &'static DslFnDef) -> [(Checksum, Checksum, Vec<Covered>); 3] {
    let migrations = [
        Covering(def, MigrationKind::Incremental),
        Covering(def, MigrationKind::Snapshot),
    ];
    let catalog =
        Catalog::new("primary", VersionScheme::Numbered, &migrations).expect("valid catalog");
    let incremental = catalog.incrementals().next().expect("incremental");
    let snapshot = catalog.snapshots().next().expect("snapshot");

    assert!(
        snapshot.is_dialect_dependent(),
        "the snapshot covers a dialect-dependent checksum"
    );

    DIALECTS.map(|dialect| {
        (
            incremental.checksum_for(dialect),
            snapshot.checksum_for(dialect),
            snapshot.covers_for(dialect).collect(),
        )
    })
}

#[test]
fn a_snapshot_covers_an_incremental_by_its_target_checksum() {
    let fold = covered(&FOLD);
    let changed = covered(&SQLITE_TRIMMED);

    for (incremental, _, covers) in &fold {
        assert_eq!(covers.len(), 1);
        assert_eq!(covers[0].checksum, *incremental);
    }

    assert_eq!(fold[0], changed[0], "PostgreSQL's snapshot is unchanged");
    assert_eq!(fold[1], changed[1], "MySQL's snapshot is unchanged");
    assert_ne!(
        fold[2].1, changed[2].1,
        "SQLite's snapshot covers the new lowering"
    );
}

#[test]
fn a_snapshot_names_the_covered_incremental_whose_lowering_panicked() {
    let migrations = [
        Covering(&SQLITE_PANICS, MigrationKind::Incremental),
        Covering(&SQLITE_PANICS, MigrationKind::Snapshot),
    ];

    let catalog =
        Catalog::new("primary", VersionScheme::Numbered, &migrations).expect("valid catalog");
    let incremental = catalog.incrementals().next().expect("incremental");
    let snapshot = catalog.snapshots().next().expect("snapshot");

    assert_eq!(
        snapshot.try_checksum_for(DialectId::Sqlite),
        Err(LoweringPanicked {
            version: incremental.version,
            dialect: DialectId::Sqlite,
        })
    );
    assert!(snapshot.try_checksum_for(DialectId::Postgres).is_ok());
}

#[test]
fn every_dialect_has_a_cache_slot() {
    let dialects = [
        DialectId::Postgres,
        DialectId::MySql,
        DialectId::Sqlite,
        DialectId::Memory,
    ];
    let migrations = [Planned(Fixed(planless(), || indexed(&COUNTED)))];

    let catalog =
        Catalog::new("primary", VersionScheme::Numbered, &migrations).expect("valid catalog");
    let entry = catalog.entries().next().expect("one entry");
    let mut slots = dialects.map(|dialect| identity::slot(dialect).expect("a cache slot"));

    for dialect in dialects.into_iter().chain(dialects) {
        assert!(entry.try_checksum_for(dialect).is_ok());
    }

    slots.sort_unstable();

    assert_eq!(slots, [0, 1, 2, 3], "one distinct slot per dialect");
    assert_eq!(identity::SLOTS, dialects.len());
    assert_eq!(
        LOWERINGS.load(Ordering::SeqCst),
        dialects.len(),
        "each dialect's checksum is computed once"
    );
}
