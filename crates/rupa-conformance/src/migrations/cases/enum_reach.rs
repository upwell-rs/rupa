use rupa::DialectId;
use rupa::migrate::schema::TypeRef;
use rupa::migrate::{Error, Execution, Plan, Planned, RunError, ValidationError, Warning};

use super::portable_enums::{
    BUSY, DRAFTS_IN_PROGRESS, IN_PROGRESS, create_busy, described, numbered, write_busy,
};
use super::support::{
    dialect, history, planned, planned_snapshot, replay, script, snapshot_of, version,
};
use super::{Harness, Inspect as _, Session, catalog};
use crate::migrations::fixture::{
    PlanOrScript, Plans, SqlPlan, add_and_comment_mood, add_late, add_moods, create_drafts,
    create_drafts_by_another_name, create_job_state, create_jobs_and_drafts,
    drop_drafts_and_job_state, keep_busy, move_moods, rename_busy,
};

/// `plan` as the planned migration at `version`.
fn step<H: Harness>(version: &'static str, plan: fn() -> Plan) -> PlanOrScript {
    PlanOrScript::Planned(Planned(Plans(planned::<H>(version), plan)))
}

/// A migration that creates a table and doesn't tell of it.
fn marker<H: Harness>(version: &'static str) -> PlanOrScript {
    PlanOrScript::Script(script::<H>(version, "CREATE TABLE markers (id INTEGER)"))
}

/// What [`create_jobs_and_drafts`] sends, as one script.
fn jobs_and_drafts<H: Harness>(h: &H) -> &'static str {
    let entries = [step::<H>("1", create_jobs_and_drafts)];
    let catalog = catalog(&entries);
    let plan = wait!(h, catalog.plan(h.connect())).expect("the plan renders");
    let sent: Vec<_> = plan
        .steps
        .into_iter()
        .flat_map(|step| match step.execution {
            Execution::Static(scripts) => scripts,
            other => panic!("the tables have a fixed script: {other:?}"),
        })
        .collect();

    sent.join(";\n").leak()
}

/// The snapshot of [`create_jobs_and_drafts`] in SQL, which rupa reads.
fn in_sql<H: Harness>(h: &H) -> PlanOrScript {
    PlanOrScript::Sql(Planned(SqlPlan(
        planned_snapshot::<H>("1"),
        jobs_and_drafts(h),
    )))
}

/// What each of `steps` sends.
fn executions<'s>(steps: &'s [rupa::migrate::Step<'_>]) -> Vec<&'s Execution> {
    steps.iter().map(|step| &step.execution).collect()
}

/// An enum changes the same on a target that starts from a snapshot whose
/// body doesn't tell what it makes, be it a script, a plan with a step that
/// isn't rupa's or SQL that names no enum, as on one that ran what the
/// snapshot covers.
/// The preview shows it, in that run and in a later one, and a migration
/// without a plan in between changes nothing of it.
pub(super) fn case_an_enum_changes_whatever_snapshot_a_target_starts_from<H: Harness>(h: &mut H) {
    let snapshots = [
        PlanOrScript::Script(snapshot_of::<H>("1", jobs_and_drafts(h))),
        PlanOrScript::Planned(Planned(Plans(planned_snapshot::<H>("1"), || {
            create_jobs_and_drafts().sql("CREATE TABLE extras (id INTEGER)")
        }))),
        in_sql(h),
    ];
    let mut entries = vec![
        step::<H>("1", create_jobs_and_drafts),
        marker::<H>("2"),
        step::<H>("3", add_late),
        step::<H>("4", rename_busy),
    ];

    wait!(h, h.connect().apply(&catalog(&entries))).expect("every incremental runs");

    let replayed = described(h);

    for (case, snapshot) in snapshots.into_iter().enumerate() {
        entries.insert(1, snapshot);

        let all = catalog(&entries);
        let full = replay("4");

        h.reset();

        let expected = wait!(h, all.plan_with(h.connect(), &full)).expect("the plan renders");
        let fresh = wait!(h, all.plan(h.connect())).expect("the plan renders");

        assert_eq!(fresh.warnings, []);
        assert_eq!(
            executions(&fresh.steps[1..]),
            executions(&expected.steps[1..])
        );

        wait!(h, h.connect().apply(&catalog(&entries[..2]))).expect("the snapshot runs");
        write_busy(h);

        let later = wait!(h, all.plan(h.connect())).expect("the plan renders");

        assert_eq!(executions(&later.steps), executions(&expected.steps[1..]));

        h.reset();

        let report = wait!(h, h.connect().apply(&all)).expect("the snapshot and the rest run");

        assert_eq!(report.snapshot, Some(version("1")));
        assert_eq!(report.warnings, []);

        h.execute("DROP TABLE IF EXISTS extras");

        assert_eq!(described(h), replayed, "snapshot {case}");

        write_late(h);
        h.reset();
        entries.remove(1);
    }
}

/// A target that starts from a snapshot in SQL takes a new label, and a
/// renamed one in the rows of the snapshot's own tables, and nothing is
/// warned of.
pub(super) fn case_an_enum_changes_in_the_tables_of_a_snapshot_in_sql<H: Harness>(h: &mut H) {
    let entries = [
        step::<H>("1", create_jobs_and_drafts),
        in_sql(h),
        step::<H>("2", add_late),
        step::<H>("3", rename_busy),
    ];

    h.reset();

    let started = wait!(h, h.connect().apply(&catalog(&entries[..2]))).expect("the snapshot runs");

    assert_eq!(started.snapshot, Some(version("1")));

    write_busy(h);

    let report = wait!(h, h.connect().apply(&catalog(&entries))).expect("the labels change");

    assert_eq!(report.warnings, []);
    assert_eq!(h.count(IN_PROGRESS), 1);
    assert_eq!(h.count(DRAFTS_IN_PROGRESS), 1);

    write_late(h);
}

/// Writes a row whose state [`add_late`] added and one whose state
/// [`rename_busy`] renamed.
fn write_late<H: Harness>(h: &H) {
    h.execute("INSERT INTO drafts (id, state) VALUES (2, 'late'), (3, 'in ''progress''')");
}

/// A label can't be renamed to itself, as PostgreSQL refuses it. Where a
/// SQL step rupa can't read may have changed the enum, the step is sent, and
/// changes nothing on an engine without enum types.
pub(super) fn case_a_label_renamed_to_itself_keeps_its_rows<H: Harness>(h: &mut H) {
    let refused = numbered::<H>(&[create_jobs_and_drafts, keep_busy]);
    let sent = numbered::<H>(&[
        create_jobs_and_drafts,
        || Plan::new().sql("CREATE TABLE markers AS SELECT 1 AS id"),
        keep_busy,
        rename_busy,
    ]);
    let refusal = wait!(h, h.connect().apply(&catalog(&refused)));

    assert!(
        matches!(
            &refusal,
            Err(RunError::Infrastructure {
                source: Error::Validation(ValidationError::Conflict(_)),
                ..
            })
        ),
        "{refusal:?}"
    );
    assert!(!h.table_exists("_rupa_migrations"), "nothing was touched");

    create_busy(h, &sent);

    let before = described(h);
    let result = wait!(h, h.connect().apply(&catalog(&sent[..3])));

    if dialect(h) == DialectId::Postgres {
        assert!(
            matches!(&result, Err(RunError::Migration { .. })),
            "{result:?}"
        );

        return;
    }

    result.expect("nothing changes");
    h.execute("DROP TABLE markers");

    assert_eq!(described(h), before);
    assert_eq!(h.count(BUSY), 1);

    wait!(h, h.connect().apply(&catalog(&sent))).expect("the label is there to rename");

    assert_eq!(h.count(IN_PROGRESS), 1);
}

/// Dropping an enum lets go of its sets, which a SQL step may have dropped:
/// the next enum of the name changes without them.
pub(super) fn case_a_dropped_enum_lets_go_of_its_sets<H: Harness>(h: &mut H) {
    let entries = numbered::<H>(&[
        create_jobs_and_drafts,
        || Plan::new().sql("DROP TABLE jobs"),
        drop_drafts_and_job_state,
        create_job_state,
        create_drafts,
        add_late,
        rename_busy,
    ]);

    wait!(h, h.connect().apply(&catalog(&entries))).expect("the second enum changes");
    write_late(h);

    assert_eq!(h.count(DRAFTS_IN_PROGRESS), 1);
}

/// A column that names its enum with a schema changes with one that
/// doesn't.
pub(super) fn case_an_enum_by_two_names_changes_every_column<H: Harness>(h: &mut H) {
    let entries = numbered::<H>(&[
        create_job_state,
        create_drafts_by_another_name,
        add_late,
        rename_busy,
    ]);

    wait!(h, h.connect().apply(&catalog(&entries[..2]))).expect("the table is created");
    h.execute(r#"INSERT INTO drafts (id, state) VALUES (1, 'it''s "busy"')"#);

    let report = wait!(h, h.connect().apply(&catalog(&entries))).expect("the labels change");

    assert_eq!(report.warnings, []);
    assert_eq!(h.count(DRAFTS_IN_PROGRESS), 1);

    write_late(h);
}

/// A step on an enum whose columns a script made runs, and warns before and
/// after it that it may miss them, except on PostgreSQL, whose columns
/// follow their type.
pub(super) fn case_an_enum_step_warns_of_columns_it_may_miss<H: Harness>(h: &mut H) {
    let entries = [
        PlanOrScript::Script(script::<H>("1", jobs_and_drafts(h))),
        step::<H>("2", rename_busy),
    ];
    let steps = catalog(&entries);
    let missed = |warnings: &[Warning]| -> Vec<_> {
        warnings
            .iter()
            .map(|warning| match warning {
                Warning::UnknownEnumColumns { version, ty, .. } => (version.to_string(), *ty),
                other => panic!("no other warning: {other}"),
            })
            .collect()
    };
    let expected = match dialect(h) {
        DialectId::Postgres => Vec::new(),
        _ => vec![("2".to_owned(), TypeRef::named("job state"))],
    };

    h.reset();
    wait!(h, h.connect().apply(&catalog(&entries[..1]))).expect("the script runs");
    write_busy(h);

    let plan = wait!(h, steps.plan(h.connect())).expect("the plan renders");
    let report = wait!(h, h.connect().apply(&steps)).expect("the step isn't refused");

    assert_eq!(missed(&plan.warnings), expected);
    assert_eq!(missed(&report.warnings), expected);
    assert_eq!(history(h), ["1", "2"]);
    assert_eq!(h.count(IN_PROGRESS) == 1, expected.is_empty());
}

/// A column a step added to a table that a script made is renamed, dropped,
/// restated and changed like any other.
pub(super) fn case_an_enum_changes_on_a_table_no_plan_makes<H: Harness>(h: &mut H) {
    let entries = [
        PlanOrScript::Script(script::<H>("1", "CREATE TABLE notes (id INTEGER)")),
        step::<H>("2", add_moods),
        step::<H>("3", move_moods),
        step::<H>("4", add_and_comment_mood),
        step::<H>("5", rename_busy),
    ];

    wait!(h, h.connect().apply(&catalog(&entries[..2]))).expect("the columns are added");
    h.execute(r#"INSERT INTO notes (id, mood) VALUES (1, 'it''s "busy"')"#);

    let report = wait!(h, h.connect().apply(&catalog(&entries))).expect("the labels change");

    assert_eq!(report.warnings, []);
    h.execute("INSERT INTO entries (id, state) VALUES (2, 'late'), (3, 'in ''progress''')");
    assert_eq!(
        h.count("SELECT count(*) FROM entries WHERE state = 'in ''progress'''"),
        2
    );
}
