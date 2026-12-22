use enumset::EnumSet;
use rupa::migrate::{MigrationKind, Plan, Planned, PlannedMigration, RevertTarget};
use rupa::prelude::*;
use rupa::sql::SchemaError;
use rupa::{DialectId, insert, select};

use super::support::{dialect, planned, replay, schema_refusal, version};
use super::{Harness, Inspect as _, Revert as _, Session, catalog, read_schema};
use crate::migrations::fixture::read::describe;
use crate::migrations::fixture::{
    Draft, Job, JobState, Plans, UndonePlans, Work, WorkState, add_late, change_odd_labels,
    create_drafts, create_job_state, create_jobs, create_jobs_and_drafts, create_odd_labels,
    create_work_as_moved, drop_jobs_and_drafts, drop_work, move_jobs, rename_busy,
    rename_job_state, rename_late, restore_busy,
};

/// The rows that still have the label [`rename_busy`] renames.
pub(super) const BUSY: &str = r#"SELECT count(*) FROM jobs WHERE state = 'it''s "busy"'"#;

/// The rows that have its new label.
pub(super) const IN_PROGRESS: &str = "SELECT count(*) FROM jobs WHERE state = 'in ''progress'''";

/// The drafts that have it.
pub(super) const DRAFTS_IN_PROGRESS: &str =
    "SELECT count(*) FROM drafts WHERE state = 'in ''progress'''";

/// `plans` as migrations `1`, `2` and so on.
pub(super) fn numbered<H: Harness>(plans: &[fn() -> Plan]) -> Vec<Planned<Plans>> {
    const VERSIONS: [&str; 8] = ["1", "2", "3", "4", "5", "6", "7", "8"];

    plans
        .iter()
        .zip(VERSIONS)
        .map(|(plan, version)| Planned(Plans(planned::<H>(version), *plan)))
        .collect()
}

/// Everything the target's schema has.
pub(super) fn described<H: Harness>(h: &H) -> String {
    describe(&wait!(h, read_schema(&mut h.connect())).expect("the schema is read"))
}

/// Writes a busy [`Job`] and a busy [`Draft`].
pub(super) fn write_busy<H: Harness>(h: &H) {
    let session = h.connect();
    let job = Job {
        id: 1,
        state: JobState::Busy,
        previous: None,
        past: JobState::Busy | JobState::Done,
    };
    let draft = Draft {
        id: 1,
        state: JobState::Busy,
    };

    wait!(h, insert::<Job>().value(&job).affected().execute(&session)).expect("the job is written");
    wait!(
        h,
        insert::<Draft>().value(&draft).affected().execute(&session)
    )
    .expect("the draft is written");
}

/// Applies the first of `entries`, which creates the tables of [`Job`] and
/// [`Draft`], and calls [`write_busy`].
pub(super) fn create_busy<H: Harness>(
    h: &H,
    entries: &[Planned<impl PlannedMigration + Send + Sync>],
) {
    wait!(h, h.connect().apply(&catalog(&entries[..1]))).expect("the tables are created");
    write_busy(h);
}

/// The jobs in the order of their ids, as [`Work`].
fn work<H: Harness>(h: &H) -> Vec<Work> {
    wait!(
        h,
        select::<Work>()
            .order_by(Work::ID.asc())
            .all()
            .execute(&h.connect())
    )
    .expect("the later labels decode")
}

/// One catalog creates an enum, uses it in columns and a set, moves and
/// drops some of them, adds a label before the others, renames one that rows
/// have, uses the enum again, renames it and drops it, on every engine. Rows
/// keep their values, sets included, whatever label moved.
pub(super) fn case_an_enum_changes_with_its_columns_on_every_engine<H: Harness>(h: &mut H) {
    let entries = numbered::<H>(&[
        create_job_state,
        create_jobs,
        move_jobs,
        add_late,
        rename_busy,
        create_drafts,
        rename_job_state,
        drop_work,
    ]);
    let written = [
        Job {
            id: 1,
            state: JobState::New,
            previous: Some(JobState::Busy),
            past: JobState::New | JobState::Busy,
        },
        Job {
            id: 2,
            state: JobState::Busy,
            previous: None,
            past: JobState::Busy | JobState::Done,
        },
        Job {
            id: 3,
            state: JobState::Done,
            previous: Some(JobState::New),
            past: EnumSet::empty(),
        },
    ];
    let mut expected = vec![
        Work {
            id: 1,
            status: WorkState::New,
            previous: Some(WorkState::Busy),
            past: WorkState::New | WorkState::Busy,
        },
        Work {
            id: 2,
            status: WorkState::Busy,
            previous: None,
            past: WorkState::Busy | WorkState::Done,
        },
        Work {
            id: 3,
            status: WorkState::Done,
            previous: Some(WorkState::New),
            past: EnumSet::empty(),
        },
    ];
    let late = Work {
        id: 4,
        status: WorkState::Late,
        previous: Some(WorkState::Late),
        past: EnumSet::all(),
    };

    wait!(h, h.connect().apply(&catalog(&entries[..2]))).expect("the enum is used");
    wait!(
        h,
        insert::<Job>()
            .values(&written)
            .affected()
            .execute(&h.connect())
    )
    .expect("the first labels bind");

    let report = wait!(h, h.connect().apply(&catalog(&entries[..7]))).expect("the enum changes");

    assert_eq!(report.warnings, []);
    assert_eq!(work(h), expected);

    wait!(
        h,
        insert::<Work>()
            .value(&late)
            .affected()
            .execute(&h.connect())
    )
    .expect("the new label binds");
    expected.push(late);

    assert_eq!(work(h), expected);

    h.execute("INSERT INTO work (id, past) SELECT 5, past FROM work WHERE id = 3");
    h.execute("INSERT INTO drafts (id, state) VALUES (1, 'late'), (2, 'in ''progress''')");

    assert_eq!(
        h.count("SELECT count(*) FROM work WHERE id = 5 AND status = 'done'"),
        1,
        "the default stays"
    );

    wait!(h, h.connect().apply(&catalog(&entries))).expect("the tables and the enum are dropped");

    assert!(!h.table_exists("work") && !h.table_exists("drafts"));
}

/// A step does the same on a target that ran every migration at once, that
/// ran them one run at a time, and that started from a snapshot, and leaves
/// the same schema.
pub(super) fn case_an_enum_is_known_however_the_target_got_there<H: Harness>(h: &mut H) {
    let mut entries = numbered::<H>(&[
        create_job_state,
        create_jobs,
        move_jobs,
        add_late,
        rename_busy,
        create_drafts,
        rename_late,
    ]);
    let mut metadata = *planned::<H>("5");

    metadata.kind = MigrationKind::Snapshot;
    entries.push(Planned(Plans(
        Box::leak(Box::new(metadata)),
        create_work_as_moved,
    )));

    let all = catalog(&entries);
    let plan = |h: &H| -> Vec<_> {
        wait!(h, all.plan_with(h.connect(), &replay("7")))
            .expect("the plan renders")
            .steps
            .into_iter()
            .map(|step| step.execution)
            .collect()
    };
    let fresh = plan(h);

    wait!(h, h.connect().apply_with(&all, &replay("7"))).expect("every incremental runs");

    let expected = described(h);

    h.reset();

    for ran in 1..=7 {
        assert_eq!(plan(h), fresh[ran - 1..], "before migration {ran}");

        wait!(h, h.connect().apply(&catalog(&entries[..ran]))).expect("one more migration runs");
    }

    assert_eq!(described(h), expected, "one run for each migration");

    h.reset();

    let report = wait!(h, h.connect().apply(&all)).expect("the snapshot and the rest run");

    assert_eq!(report.snapshot, Some(version("5")));
    assert_eq!(described(h), expected, "from the snapshot");
}

/// Reverting a renamed label renames it back in the rows, after which it can
/// be renamed again.
pub(super) fn case_a_renamed_label_reverts_with_its_rows<H: Harness>(h: &mut H) {
    let entries = [
        Planned(UndonePlans(
            planned::<H>("1"),
            create_jobs_and_drafts,
            drop_jobs_and_drafts,
        )),
        Planned(UndonePlans(planned::<H>("2"), rename_busy, restore_busy)),
    ];
    let steps = catalog(&entries);

    create_busy(h, &entries);

    for _ in 0..2 {
        wait!(h, h.connect().apply(&steps)).expect("the label is renamed");

        assert_eq!(h.count(IN_PROGRESS), 1);

        wait!(h, steps.revert(h.connect(), RevertTarget::Last(1))).expect("it is renamed back");

        assert_eq!(h.count(BUSY), 1);
    }

    wait!(h, steps.revert(h.connect(), RevertTarget::Last(1))).expect("the enum is dropped");

    assert!(!h.table_exists("jobs"));
}

/// Labels with backslashes and quotes are created, added and renamed as
/// they are written. MySQL reads a backslash as its SQL mode says, so a
/// column with one is refused there.
pub(super) fn case_labels_keep_their_quotes_and_backslashes<H: Harness>(h: &mut H) {
    let entries = numbered::<H>(&[create_odd_labels, change_odd_labels]);
    let first = wait!(h, h.connect().apply(&catalog(&entries[..1])));

    if dialect(h) == DialectId::MySql {
        let refused = schema_refusal(first);

        assert!(
            matches!(refused, SchemaError::EnumLabel { .. }),
            "{refused:?}"
        );

        return;
    }

    first.expect("the enum and its table are created");
    h.execute(r"INSERT INTO odds (odd) VALUES ('a\b'), ('it''s')");
    wait!(h, h.connect().apply(&catalog(&entries))).expect("the labels change");
    h.execute(r#"INSERT INTO odds (odd) VALUES ('\''"')"#);

    for label in [r"it''s a\\b", "it''s", r#"\''""#] {
        assert_eq!(
            h.count(&format!("SELECT count(*) FROM odds WHERE odd = '{label}'")),
            1,
            "{label}"
        );
    }
}
