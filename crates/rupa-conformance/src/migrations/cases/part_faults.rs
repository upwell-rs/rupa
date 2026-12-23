use std::panic::{AssertUnwindSafe, catch_unwind};

use rupa::DialectId;
use rupa::migrate::{ApplyReport, Recovery, RecoveryAction, RunError};

use super::parts::entries;
use super::support::{busy, dialect, history, through, transactional};
use super::{Apply, Faulty, Harness, Inspect, Recover, catalog, versions};
use crate::migrations::fixture::{Fault, Moment, three_parts};

/// A step of the attempt at the migration in parts, as the session sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Start,
    Begin,
    Script,
    Commit,
}

/// Every step of an attempt that runs all three parts, in order.
const STEPS: [Step; 10] = [
    Step::Start,
    Step::Begin,
    Step::Script,
    Step::Commit,
    Step::Begin,
    Step::Script,
    Step::Commit,
    Step::Begin,
    Step::Script,
    Step::Commit,
];

/// Every place a fault can hit the attempt, and the parts that are committed
/// once it did.
fn faults() -> impl Iterator<Item = (usize, Moment, i64)> {
    (0..STEPS.len()).flat_map(|step| {
        [Moment::Before, Moment::After].map(|moment| {
            let done = step + usize::from(moment == Moment::After);
            let commits = STEPS[..done]
                .iter()
                .filter(|step| **step == Step::Commit)
                .count();

            (step, moment, commits as i64)
        })
    })
}

/// Applies the control tables to a target that is empty again.
fn prepare<H: Harness>(h: &mut H) {
    h.reset();
    wait!(
        h,
        catalog(&entries::<H>(three_parts)).apply_with(h.connect(), &through("1"))
    )
    .expect("the control tables");
}

/// Checks that `committed` parts are in the database, each once, that the
/// journal says the same, and that status and the next apply agree.
fn assert_committed<H: Harness>(h: &H, committed: i64, context: &str) {
    let entries = entries::<H>(three_parts);
    let whole = catalog(&entries);
    let finished = committed == 3;
    let made = (1..=3)
        .filter(|part| h.table_exists(&format!("made_{part}")))
        .collect::<Vec<i64>>();

    assert_eq!(made, (1..=committed).collect::<Vec<_>>(), "{context}");
    assert_eq!(
        h.count("SELECT count(*) FROM log"),
        committed,
        "each part ran once, {context}"
    );
    assert_eq!(
        h.count("SELECT count(*) FROM _rupa_migrations WHERE kind = 'covered' AND status = 'part'"),
        committed.min(2),
        "the journal holds a row of each part but the last, {context}"
    );
    assert_eq!(history(h).len(), 1 + usize::from(finished), "{context}");
    assert!(!h.table_exists("final"), "nothing later ran, {context}");

    let status = wait!(h, whole.status(h.connect())).expect("status");
    let parts = status.unfinished.map_or(0, |left| left.parts as i64);

    assert_eq!(parts, if finished { 0 } else { committed }, "{context}");
}

/// Applies the whole catalog once and checks that it goes on after
/// `committed` parts: only an owner claim, which SQLite keeps, comes between.
fn assert_continues<H: Harness>(h: &H, committed: i64, context: &str) {
    let entries = entries::<H>(three_parts);
    let whole = catalog(&entries);
    let release = Recovery::new(RecoveryAction::ReleaseClaim, "the runner has stopped");
    let mut report = wait!(h, whole.apply(h.connect()));

    if busy(&report) {
        assert_eq!(dialect(h), DialectId::Sqlite, "{context}");
        wait!(h, whole.recover(h.connect(), &release)).expect("the stale claim is released");
        assert_committed(h, committed, context);
        report = wait!(h, whole.apply(h.connect()));
    }

    let report = report.unwrap_or_else(|error| panic!("the next apply runs, {context}: {error}"));
    let expected: &[&str] = if committed == 3 { &["3"] } else { &["2", "3"] };

    assert_eq!(versions(&report), expected, "{context}");
    assert_eq!(report.unfinished, None);
    assert_eq!(
        h.count("SELECT count(*) FROM log"),
        3,
        "no part ran twice or was skipped, {context}"
    );
    assert_eq!(history(h), ["1", "2", "3"], "{context}");
    assert!(
        wait!(h, whole.apply(h.connect()))
            .expect("nothing is left")
            .applied
            .is_empty(),
        "{context}"
    );
}

/// Lets `fault` hit an apply before and after every step of the attempt.
fn walk<H: Harness>(h: &mut H, fault: Fault) {
    if !transactional::<H>() {
        return;
    }

    for (step, moment, committed) in faults() {
        let context = format!("{fault:?} {moment:?} step {step}, {:?}", STEPS[step]);
        let entries = entries::<H>(three_parts);
        let whole = catalog(&entries);

        prepare(h);

        let session = Faulty::new(h.connect(), step, moment, fault);
        let run = catch_unwind(AssertUnwindSafe(|| {
            wait!(h, whole.apply_with(session, &through("2")))
        }));

        match (fault, run) {
            (Fault::Death, Err(_)) => {}
            (Fault::Loss, Ok(Err(error))) => {
                let left = error
                    .report()
                    .unfinished
                    .as_ref()
                    .map_or(0, |left| left.parts as i64);

                assert!(
                    left <= committed,
                    "it reports no part it can't know of, {context}"
                );
            }
            (_, run) => panic!("the fault hits, {context}: {run:?}"),
        }

        assert_committed(h, committed, &context);
        assert_continues(h, committed, &context);
    }
}

pub(super) fn case_a_run_that_dies_anywhere_is_continued<H: Harness>(h: &mut H) {
    walk(h, Fault::Death);
}

pub(super) fn case_a_run_that_loses_its_connection_anywhere_is_continued<H: Harness>(h: &mut H) {
    walk(h, Fault::Loss);
}

/// Lets each part fail once: `break_part` prepares that on the target, and
/// `repair` undoes it.
fn fail_each<H: Harness>(
    h: &mut H,
    break_part: impl Fn(&H, i64),
    repair: impl Fn(&H, i64),
    check: impl Fn(&ApplyReport, i64),
) {
    for part in 1..=3 {
        let context = format!("part {part}");
        let entries = entries::<H>(three_parts);
        let whole = catalog(&entries);

        prepare(h);
        break_part(h, part);

        for _ in 0..2 {
            let result = wait!(h, whole.apply(h.connect()));

            match result {
                Err(
                    RunError::Migration { report, .. } | RunError::Infrastructure { report, .. },
                ) => {
                    check(&report, part - 1);
                }
                other => panic!("{context} fails: {other:?}"),
            }

            assert_committed(h, part - 1, &context);
        }

        repair(h, part);
        assert_continues(h, part - 1, &context);
    }
}

pub(super) fn case_a_part_that_fails_is_run_again<H: Harness>(h: &mut H) {
    if !transactional::<H>() {
        return;
    }

    fail_each(
        h,
        |h, part| h.execute(&format!("DROP TABLE source_{part}")),
        |h, part| h.execute(&format!("CREATE TABLE source_{part} (id INTEGER)")),
        |report, committed| {
            let left = report.unfinished.as_ref().map_or(0, |left| left.parts);

            assert_eq!(left as i64, committed);
        },
    );
}

/// The parts' rows of `log` need one in `gate` when they commit.
pub(super) fn case_a_part_whose_commit_is_refused_is_run_again<H: Harness>(h: &mut H) {
    if !transactional::<H>() {
        return;
    }

    fail_each(
        h,
        |h, part| h.execute(&format!("DELETE FROM gate WHERE part = {part}")),
        |h, part| h.execute(&format!("INSERT INTO gate VALUES ({part})")),
        |_, _| {},
    );
}

/// The journal has two ids left, for the attempt and the row of part 1, so
/// part 2 can't be recorded and rolls back.
pub(super) fn case_a_part_the_journal_cannot_record_rolls_back<H: Harness>(h: &mut H) {
    if !transactional::<H>() {
        return;
    }

    let entries = entries::<H>(three_parts);
    let used = i64::MAX - 2;

    prepare(h);
    h.execute(&if dialect(h) == DialectId::Sqlite {
        format!(
            "UPDATE _rupa_migrations SET id = {used} WHERE id = (SELECT max(id) FROM _rupa_migrations);
             UPDATE sqlite_sequence SET seq = {used} WHERE name = '_rupa_migrations';"
        )
    } else {
        format!("SELECT setval(pg_get_serial_sequence('_rupa_migrations', 'id'), {used})")
    });
    wait!(h, catalog(&entries).apply(h.connect())).expect_err("part 2 gets no row");
    assert_committed(h, 1, "part 2 got no row");
}

/// PostgreSQL only, whose triggers can wait for the commit and end their own
/// backend in it.
pub(super) fn case_a_part_whose_backend_dies_in_its_commit_is_run_again<H: Harness>(h: &mut H) {
    if dialect(h) != DialectId::Postgres {
        return;
    }

    fail_each(
        h,
        |h, part| {
            h.execute(&format!(
                "CREATE FUNCTION die() RETURNS trigger LANGUAGE plpgsql AS
                     'BEGIN PERFORM pg_terminate_backend(pg_backend_pid()); RETURN NULL; END';
                 CREATE CONSTRAINT TRIGGER die AFTER INSERT ON log DEFERRABLE INITIALLY DEFERRED
                     FOR EACH ROW WHEN (NEW.part = {part}) EXECUTE FUNCTION die();"
            ));
        },
        |h, _| h.execute("DROP TRIGGER die ON log; DROP FUNCTION die();"),
        |_, _| {},
    );
}
