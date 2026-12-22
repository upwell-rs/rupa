use enumset::EnumSet;
use rupa::migrate::{
    EnumColumnError, Error, MigrationKind, Plan, Planned, Recovery, RecoveryAction, RevertTarget,
    RunError, ValidationError,
};
use rupa::prelude::*;
use rupa::sql::SchemaError;
use rupa::{DialectId, insert, select};

use super::support::{dialect, history, planned, replay, schema_refusal, version};
use super::{Harness, Inspect as _, Recover as _, Revert as _, Session, catalog, read_schema};
use crate::migrations::fixture::read::describe;
use crate::migrations::fixture::{
    Draft, Job, JobState, Plans, UndonePlans, Work, WorkState, add_late, change_odd_labels,
    create_busy_drafts, create_drafts, create_job_state, create_jobs, create_jobs_and_drafts,
    create_odd_labels, create_work_as_moved, drop_jobs_and_drafts, drop_work, move_jobs,
    rename_busy, rename_job_state, rename_late, restore_busy,
};

/// The rows that still have the label [`rename_busy`] renames.
const BUSY: &str = r#"SELECT count(*) FROM jobs WHERE state = 'it''s "busy"'"#;

/// The rows that have its new label.
const IN_PROGRESS: &str = "SELECT count(*) FROM jobs WHERE state = 'in ''progress'''";

/// `plans` as migrations `1`, `2` and so on.
fn numbered<H: Harness>(plans: &[fn() -> Plan]) -> Vec<Planned<Plans>> {
    const VERSIONS: [&str; 8] = ["1", "2", "3", "4", "5", "6", "7", "8"];

    plans
        .iter()
        .zip(VERSIONS)
        .map(|(plan, version)| Planned(Plans(planned::<H>(version), *plan)))
        .collect()
}

/// The column a migration was refused for.
fn refused_column<E: std::error::Error, R: std::fmt::Debug>(
    result: Result<impl Sized, RunError<E, Error<E>, R>>,
) -> EnumColumnError {
    match result {
        Err(RunError::Migration {
            source: Error::Validation(ValidationError::EnumColumn(error)),
            cleanup,
            ..
        }) => {
            assert!(cleanup.is_empty(), "nothing is uncertain: {cleanup:?}");

            *error
        }
        Err(other) => panic!("expected a refused column, got {other}"),
        Ok(_) => panic!("expected a refused column, but the run went ahead"),
    }
}

/// Everything the target's schema has.
fn described<H: Harness>(h: &H) -> String {
    describe(&wait!(h, read_schema(&mut h.connect())).expect("the schema is read"))
}

/// Writes a busy [`Job`] and a busy [`Draft`].
fn write_busy<H: Harness>(h: &H) {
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
    let plan = |h: &H| {
        let plan = wait!(h, all.plan_with(h.connect(), &replay("7"))).expect("the plan renders");
        let steps: Vec<_> = plan
            .steps
            .iter()
            .map(|step| step.execution.clone())
            .collect();

        steps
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

    wait!(h, h.connect().apply(&catalog(&entries[..1]))).expect("the tables are created");
    write_busy(h);

    for _ in 0..2 {
        wait!(h, h.connect().apply(&steps)).expect("the label is renamed");

        assert_eq!(h.count(IN_PROGRESS), 1);

        wait!(h, steps.revert(h.connect(), RevertTarget::Last(1))).expect("it is renamed back");

        assert_eq!(h.count(BUSY), 1);
    }

    wait!(h, steps.revert(h.connect(), RevertTarget::Last(1))).expect("the enum is dropped");

    assert!(!h.table_exists("jobs"));
}

/// Without enum types, a step on an enum whose column is gone, or has other
/// labels than the plans say, is refused before any other column of the
/// enum changes, and runs once the column is as planned.
pub(super) fn case_an_enum_step_refuses_a_column_that_isnt_as_planned<H: Harness>(h: &mut H) {
    let entries = numbered::<H>(&[create_jobs_and_drafts, rename_busy]);
    let table = "drafts".to_owned();
    let column = "state".to_owned();
    let mysql = dialect(h) == DialectId::MySql;

    if dialect(h) == DialectId::Postgres {
        return;
    }

    wait!(h, h.connect().apply(&catalog(&entries[..1]))).expect("the tables are created");
    write_busy(h);

    let before = described(h);

    h.execute("ALTER TABLE drafts RENAME COLUMN state TO other");

    assert_eq!(
        refused_column(wait!(h, h.connect().apply(&catalog(&entries)))),
        EnumColumnError::Missing {
            table: table.clone(),
            column: column.clone()
        }
    );

    h.execute("ALTER TABLE drafts RENAME COLUMN other TO state");

    if mysql {
        h.execute(r#"ALTER TABLE drafts MODIFY state ENUM('it''s "busy"', 'new') NOT NULL"#);

        assert_eq!(
            refused_column(wait!(h, h.connect().apply(&catalog(&entries)))),
            EnumColumnError::Labels {
                table: table.clone(),
                column: column.clone(),
                expected: ["new", "it's \"busy\"", "done"].map(str::to_owned).to_vec(),
                found: ["it's \"busy\"", "new"].map(str::to_owned).to_vec(),
            }
        );

        h.execute("ALTER TABLE drafts MODIFY state VARCHAR(20) NOT NULL");

        assert_eq!(
            refused_column(wait!(h, h.connect().apply(&catalog(&entries)))),
            EnumColumnError::Type {
                table,
                column,
                found: "varchar(20)".to_owned()
            }
        );

        h.execute(
            r#"ALTER TABLE drafts MODIFY state ENUM('new', 'it''s "busy"', 'done')
               CHARACTER SET utf8mb4 COLLATE utf8mb4_bin NOT NULL"#,
        );
    }

    assert_eq!(described(h), before, "nothing changed");
    assert_eq!(h.count(BUSY), 1, "no row changed");
    assert_eq!(history(h), ["1"]);

    wait!(h, h.connect().apply(&catalog(&entries))).expect("the columns are as planned");

    assert_eq!(h.count(IN_PROGRESS), 1);
}

/// A default that is the renamed label changes with it, except on SQLite,
/// which can't change a default and refuses the step.
pub(super) fn case_a_renamed_label_changes_the_default<H: Harness>(h: &mut H) {
    let entries = numbered::<H>(&[create_busy_drafts, rename_busy]);
    let result = wait!(h, h.connect().apply(&catalog(&entries)));

    if dialect(h) == DialectId::Sqlite {
        assert_eq!(
            refused_column(result),
            EnumColumnError::Default {
                table: "drafts".to_owned(),
                column: "state".to_owned(),
                label: "it's \"busy\"".to_owned(),
            }
        );
        assert_eq!(history(h), ["1"]);

        return;
    }

    result.expect("the label is renamed");
    h.execute("INSERT INTO drafts (id) VALUES (1)");

    assert_eq!(
        h.count("SELECT count(*) FROM drafts WHERE state = 'in ''progress'''"),
        1
    );
}

/// What a MySQL column has beside its labels survives both steps: that it
/// is required, its default, comment, collation and position, and so do an
/// index and a foreign key on it.
pub(super) fn case_the_rest_of_a_mysql_enum_column_survives<H: Harness>(h: &mut H) {
    let entries = numbered::<H>(&[create_jobs_and_drafts, add_late, rename_busy]);

    if dialect(h) != DialectId::MySql {
        return;
    }

    wait!(h, h.connect().apply(&catalog(&entries[..1]))).expect("the tables are created");
    h.execute(
        r#"ALTER TABLE jobs
             MODIFY state ENUM('new', 'it''s "busy"', 'done')
               CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_as_cs
               NOT NULL DEFAULT 'it''s "busy"' COMMENT 'it''s \\ "it''s"' FIRST,
             ADD COLUMN changed DATETIME NOT NULL DEFAULT '2020-01-01' ON UPDATE CURRENT_TIMESTAMP,
             ADD UNIQUE INDEX jobs_state (state)"#,
    );
    h.execute(
        r#"ALTER TABLE drafts
             MODIFY state ENUM('new', 'it''s "busy"', 'done')
               CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_as_cs NOT NULL,
             ADD CONSTRAINT drafts_state FOREIGN KEY (state) REFERENCES jobs (state)"#,
    );
    write_busy(h);
    wait!(h, h.connect().apply(&catalog(&entries))).expect("the labels change");

    assert_eq!(h.count(IN_PROGRESS), 1);
    assert_eq!(
        h.count(
            r#"SELECT count(*) FROM information_schema.COLUMNS
               WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = 'jobs' AND COLUMN_NAME = 'state'
                 AND COLUMN_TYPE = 'enum(''late'',''new'',''in ''''progress'''''',''done'')'
                 AND COLLATION_NAME = 'utf8mb4_0900_as_cs' AND IS_NULLABLE = 'NO'
                 AND COLUMN_DEFAULT = 'in ''progress''' AND COLUMN_COMMENT = 'it''s \\ "it''s"'
                 AND ORDINAL_POSITION = 1 AND COLUMN_KEY = 'UNI'"#
        ),
        1
    );
    assert_eq!(
        h.count("SELECT count(*) FROM jobs WHERE changed = '2020-01-01'"),
        1,
        "the rename isn't an update of the row"
    );
    assert_eq!(
        h.count(
            "SELECT count(*) FROM drafts JOIN jobs USING (state) WHERE state = 'in ''progress'''"
        ),
        1,
        "the referencing column follows"
    );
}

/// A foreign key from a column no plan knows of keeps MySQL checking keys,
/// which then refuses to move the labels under it. Nothing changes.
pub(super) fn case_a_mysql_key_from_an_unknown_column_holds<H: Harness>(h: &mut H) {
    let entries = numbered::<H>(&[create_jobs_and_drafts, add_late]);

    if dialect(h) != DialectId::MySql {
        return;
    }

    wait!(h, h.connect().apply(&catalog(&entries[..1]))).expect("the tables are created");
    h.execute("ALTER TABLE jobs ADD UNIQUE INDEX jobs_state (state)");
    h.execute(
        r#"CREATE TABLE audits (
             state ENUM('new', 'it''s "busy"', 'done')
               CHARACTER SET utf8mb4 COLLATE utf8mb4_bin NOT NULL,
             CONSTRAINT audits_state FOREIGN KEY (state) REFERENCES jobs (state)
           )"#,
    );
    write_busy(h);
    h.execute(r#"INSERT INTO audits VALUES ('it''s "busy"')"#);

    let before = described(h);
    let refused = wait!(h, h.connect().apply(&catalog(&entries)));

    assert!(
        matches!(&refused, Err(RunError::Migration { .. })),
        "{refused:?}"
    );
    assert_eq!(described(h), before);
    assert_eq!(
        h.count("SELECT count(*) FROM audits JOIN jobs USING (state)"),
        1
    );
}

/// A rename that fails after it changed the first column is undone with its
/// transaction on SQLite. On MySQL, which commits each statement, it leaves
/// the attempt uncertain; recovered as it is, the next apply goes on with
/// the columns that are unfinished.
pub(super) fn case_an_interrupted_rename_is_finished_by_the_next_apply<H: Harness>(h: &mut H) {
    let entries = numbered::<H>(&[create_jobs_and_drafts, rename_busy]);
    let steps = catalog(&entries);
    let trigger = match dialect(h) {
        DialectId::MySql => {
            "CREATE TRIGGER halted BEFORE UPDATE ON drafts FOR EACH ROW \
             SIGNAL SQLSTATE '45000' SET MESSAGE_TEXT = 'halted'"
        }
        DialectId::Sqlite => {
            "CREATE TRIGGER halted BEFORE UPDATE ON drafts BEGIN SELECT RAISE(ABORT, 'halted'); END"
        }
        _ => return,
    };

    wait!(h, h.connect().apply(&catalog(&entries[..1]))).expect("the tables are created");
    write_busy(h);
    h.execute(trigger);

    let failed = wait!(h, h.connect().apply(&steps));
    let Err(RunError::Migration { cleanup, .. }) = failed else {
        panic!("the update of the second table fails: {failed:?}");
    };

    h.execute("DROP TRIGGER halted");

    match cleanup.as_slice() {
        [] => {
            assert_eq!(dialect(h), DialectId::Sqlite);
            assert_eq!(h.count(BUSY), 1, "the first column is as it was");
        }
        [Error::Uncertain(attempt)] => {
            let kept = Recovery::new(RecoveryAction::Restored(*attempt), "the step goes on");

            assert_eq!(h.count(IN_PROGRESS), 1, "the first column is changed");
            wait!(h, steps.recover(h.connect(), &kept)).expect("the attempt is resolved");
        }
        other => panic!("at most an uncertain attempt: {other:?}"),
    }

    wait!(h, h.connect().apply(&steps)).expect("the next apply finishes");

    assert_eq!(history(h), ["1", "2"]);

    let finished = described(h);

    assert_eq!(h.count(IN_PROGRESS), 1);
    assert_eq!(
        h.count("SELECT count(*) FROM drafts WHERE state = 'in ''progress'''"),
        1
    );

    h.reset();
    wait!(h, h.connect().apply(&steps)).expect("a run without a failure");

    assert_eq!(described(h), finished);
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
