use rupa::migrate::commands::{Command, Exit};
use std::error::Error as StdError;
use std::fmt::Debug;

use rupa::migrate::{
    ApplyOptions, DatabaseColumnType, DatabaseIndexPart, DatabaseSchema, DatabaseTypeKind, Error,
    Folder, Plan, Planned, RunError, SchemaObject, ValidationError, Warning,
};

use super::support::{dialect, engine, history, planned, server_version};
use super::{Harness, Session, catalog, operate};
use crate::migrations::fixture::read::describe;
use crate::migrations::fixture::{
    Plans, SqlPlan, add_legacy_column, add_writer_column, create_writers, drop_writers,
    fold_corpus, folded_scripts, scenarios,
};

/// The versions of the corpus, in order.
const VERSIONS: [&str; 11] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11"];

/// What a conflict of a catalog dropping the writers and then changing
/// them reads as.
const DROPPED: &str = "migration 3, step 1: table `writers` was dropped by migration 2";

/// `schema` as the comparison reads it: what each column is declared as,
/// not the type rupa makes of that, keys and indexes in name order, and
/// their expressions without the quotes and parentheses rupa and each
/// engine write differently.
fn compared(mut schema: DatabaseSchema) -> String {
    let columns = schema
        .tables
        .iter_mut()
        .flat_map(|table| &mut table.columns);

    for column in columns {
        column.ty = DatabaseColumnType::Unknown;
    }

    for ty in &mut schema.types {
        if let DatabaseTypeKind::Composite(fields) = &mut ty.kind {
            fields
                .iter_mut()
                .for_each(|field| field.ty = DatabaseColumnType::Unknown);
        }
    }

    ordered(schema)
}

/// `schema` with keys and indexes in name order, and their expressions
/// [`bare`].
fn ordered(mut schema: DatabaseSchema) -> String {
    for table in &mut schema.tables {
        table
            .uniques
            .sort_by(|a, b| (&a.name, &a.columns).cmp(&(&b.name, &b.columns)));
        table
            .foreign_keys
            .sort_by(|a, b| (&a.name, &a.columns).cmp(&(&b.name, &b.columns)));
        table.indexes.sort_by(|a, b| a.name.cmp(&b.name));

        for index in &mut table.indexes {
            index.predicate = index.predicate.as_deref().map(bare);

            for part in &mut index.parts {
                if let DatabaseIndexPart::Expression(text) = part {
                    *text = bare(text);
                }
            }
        }
    }

    describe(&schema)
}

/// `expression` without quotes and parentheses.
fn bare(expression: &str) -> String {
    expression.replace(['"', '(', ')'], "")
}

/// On every engine, the schema folded from a corpus of plans reads as the
/// database does after each of its migrations.
pub(super) fn case_folded_plans_read_as_the_database_after_every_migration<H: Harness>(h: &mut H) {
    let plans = fold_corpus(dialect(h));
    let entries: Vec<_> = plans
        .iter()
        .zip(VERSIONS)
        .map(|(plan, version)| Planned(Plans(planned::<H>(version), *plan)))
        .collect();

    for (applied, version) in VERSIONS.iter().take(plans.len()).enumerate() {
        wait!(h, h.connect().apply(&catalog(&entries[..=applied])))
            .unwrap_or_else(|error| panic!("migration {version} applies: {error}"));

        let read = wait!(h, super::read_schema(&mut h.connect())).expect("the schema is read");

        assert_eq!(
            compared(fold(h, &plans[..=applied])),
            compared(read),
            "after migration {version}"
        );
    }
}

/// On every engine whose SQL rupa reads, the schema folded from scripts is
/// the one the database has after each of them, and the catalog check of the
/// same scripts refuses none.
pub(super) fn case_folded_scripts_read_as_the_database_after_every_migration<H: Harness>(
    h: &mut H,
) {
    for (name, scripts) in folded_scripts(dialect(h), server_version(h)) {
        let mut folder = Folder::new(engine(h));
        let entries: Vec<_> = scripts
            .iter()
            .enumerate()
            .map(|(index, script)| {
                let version = Box::leak((index + 1).to_string().into_boxed_str());

                Planned(SqlPlan(planned::<H>(version), script))
            })
            .collect();

        h.reset();

        for (index, script) in scripts.iter().enumerate() {
            let version = index + 1;

            wait!(h, h.connect().apply(&catalog(&entries[..version])))
                .unwrap_or_else(|error| panic!("{name}, migration {version} applies: {error}"));
            folder
                .script(&format!("{name} {version}"), 1, script)
                .unwrap_or_else(|error| panic!("the script folds: {error}"));

            let read = wait!(h, super::read_schema(&mut h.connect())).expect("the schema is read");

            assert_eq!(
                ordered(folder.clone().finish()),
                ordered(read),
                "{name}, after migration {version}"
            );
        }
    }
}

/// Migrations the database runs pass the catalog check, whatever they drop,
/// make again or name another way, and those that fold leave the schema the
/// database then has.
pub(super) fn case_the_check_refuses_nothing_the_database_runs<H: Harness>(h: &mut H) {
    let dialect = dialect(h);

    for scenario in scenarios().filter(|scenario| scenario.dialects.contains(&dialect)) {
        let entries: Vec<_> = scenario
            .plans
            .iter()
            .zip(VERSIONS)
            .map(|(plan, version)| Planned(Plans(planned::<H>(version), *plan)))
            .collect();

        h.reset();
        wait!(h, h.connect().apply(&catalog(&entries)))
            .unwrap_or_else(|error| panic!("{dialect:?}, {}: {error}", scenario.name));

        if scenario.folds {
            let read = wait!(h, super::read_schema(&mut h.connect())).expect("the schema is read");

            assert_eq!(
                compared(fold(h, scenario.plans)),
                compared(read),
                "{}",
                scenario.name
            );
        }
    }
}

/// The schema `plans` leave behind on the harness's engine.
fn fold<H: Harness>(h: &H, plans: &[fn() -> Plan]) -> DatabaseSchema {
    let mut folder = Folder::new(engine(h));

    for (plan, version) in plans.iter().zip(VERSIONS) {
        folder.plan(version, &plan()).expect("the corpus folds");
    }

    folder.finish()
}

/// A conflict is refused by `validate`, `plan` and `apply` from the catalog
/// alone, before the target is touched: on a fresh target, and on one that
/// ran some of the migrations.
pub(super) fn case_a_conflict_is_refused_before_acquisition<H: Harness>(h: &mut H) {
    let entries = [
        Planned(Plans(planned::<H>("1"), create_writers)),
        Planned(Plans(planned::<H>("2"), drop_writers)),
        Planned(Plans(planned::<H>("3"), add_writer_column)),
    ];
    let first = [Planned(Plans(planned::<H>("1"), create_writers))];
    let conflicting = catalog(&entries);

    let validated = operate(h, &conflicting, &Command::Validate(Some(engine(h))));
    let planned_run = operate(h, &conflicting, &Command::Plan(ApplyOptions::DEFAULT));

    for outcome in [&validated, &planned_run] {
        let failure = outcome.failure.as_ref().expect("refused");

        assert_ne!(outcome.exit(), Exit::Success, "{outcome:?}");
        assert!(failure.message.contains(DROPPED), "{failure:?}");
    }

    assert_refused(wait!(h, h.connect().apply(&conflicting)));
    assert!(!h.table_exists("_rupa_migrations"), "nothing was touched");

    wait!(h, h.connect().apply(&catalog(&first))).expect("the first migration applies");
    assert_refused(wait!(h, h.connect().apply(&conflicting)));
    assert_eq!(history(h), ["1"]);
    assert!(h.table_exists("writers"));
}

/// Asserts that `result` is the conflict, found before acquisition.
fn assert_refused<T: Debug, E: StdError, M: StdError>(result: Result<T, RunError<E, M>>) {
    match &result {
        Err(RunError::Infrastructure {
            source: Error::Validation(ValidationError::Conflict(conflict)),
            ..
        }) => assert_eq!(conflict.to_string(), DROPPED),
        other => panic!("refused before acquisition: {other:?}"),
    }
}

/// A name no migration creates is a warning of `validate`, and `apply`
/// sends the step, since the database may hold it: here it doesn't, so the
/// database refuses the migration.
pub(super) fn case_a_name_no_migration_creates_warns_and_is_sent<H: Harness>(h: &mut H) {
    let entries = [Planned(Plans(planned::<H>("1"), add_legacy_column))];
    let legacy = catalog(&entries);
    let validated = operate(h, &legacy, &Command::Validate(Some(engine(h))));
    let unknown: Vec<_> = validated
        .warnings()
        .iter()
        .filter_map(|warning| match warning {
            Warning::UnknownName { object, .. } => Some(object),
            _ => None,
        })
        .collect();

    assert_eq!(validated.exit(), Exit::Success, "{validated:?}");
    assert_eq!(
        unknown,
        [&SchemaObject::Table {
            schema: None,
            name: "legacy".to_owned()
        }]
    );

    let applied = wait!(h, h.connect().apply(&legacy));

    assert!(
        matches!(&applied, Err(RunError::Migration { version, .. }) if version.to_string() == "1"),
        "the database refuses the step: {applied:?}"
    );
}
