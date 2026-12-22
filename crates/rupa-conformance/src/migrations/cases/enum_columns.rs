use rupa::DialectId;
use rupa::migrate::{EnumColumnError, Error, Recovery, RecoveryAction, RunError, ValidationError};

use super::portable_enums::{BUSY, IN_PROGRESS, described, numbered, write_busy};
use super::support::{dialect, history};
use super::{Harness, Recover as _, Session, catalog};
use crate::migrations::fixture::{
    add_late, create_busy_drafts, create_jobs_and_drafts, rename_busy,
};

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
