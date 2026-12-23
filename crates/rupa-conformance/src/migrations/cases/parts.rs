use rupa::DialectId;
use rupa::migrate::{
    Blocker, Error, MigrationKind, Plan, Planned, Policy, Provenance, Recovery, RecoveryAction,
    RecoveryError, RevertTarget, RunError, Unfinished,
};

use super::support::{
    blocked, dialect, engine, history, planned, planned_snapshot, policy, supports, through,
    transactional, version,
};
use super::{Apply, Harness, Inspect, Recover, Revert, catalog, versions};
use crate::migrations::fixture::{
    CONTROL, FINAL, PLAIN_CONTROL, POSTGRES_JOURNAL, PlanOrSql, Plans, SQLITE_JOURNAL, UndonePlans,
    add_and_use_a_state, create_states, planned_with, sql, three_parts, two_parts_changed,
    undo_three_parts,
};

/// How far the migration in parts got in the apply it failed.
fn unfinished<E: std::error::Error, M: std::error::Error>(
    result: Result<rupa::migrate::ApplyReport, RunError<E, M>>,
) -> Unfinished {
    match result {
        Err(RunError::Migration { report, .. }) => {
            report.unfinished.expect("some parts are committed")
        }
        other => panic!("the migration in parts fails: {other:?}"),
    }
}

/// The control tables, a migration in `parts`, and the one after it.
pub(super) fn entries<H: Harness>(parts: fn() -> Plan) -> [PlanOrSql; 3] {
    [
        PlanOrSql::Sql(Planned(sql("1", CONTROL, policy::<H>()))),
        PlanOrSql::Plan(Planned(Plans(planned::<H>("2"), parts))),
        PlanOrSql::Sql(Planned(sql("3", FINAL, policy::<H>()))),
    ]
}

/// Lets part 2 fail, and returns what the apply left.
pub(super) fn stopped_at_two<H: Harness>(h: &H) -> Unfinished {
    let entries = entries::<H>(three_parts);
    let catalog = catalog(&entries);

    wait!(h, catalog.apply_with(h.connect(), &through("1"))).expect("the control tables");
    h.execute("DROP TABLE source_2");

    unfinished(wait!(h, catalog.apply(h.connect())))
}

pub(super) fn case_a_label_is_added_and_used_in_one_migration<H: Harness>(h: &mut H) {
    let entries = [
        Planned(Plans(planned::<H>("1"), create_states)),
        Planned(Plans(planned::<H>("2"), add_and_use_a_state)),
    ];
    let catalog = catalog(&entries);

    catalog
        .validate(engine(h))
        .expect("no check of rupa refuses the label");

    let report = wait!(h, catalog.apply(h.connect())).expect("the label is committed when used");

    assert_eq!(versions(&report), ["1", "2"]);
    assert_eq!(report.unfinished, None);
    assert_eq!(
        h.count("SELECT count(*) FROM tickets WHERE state = 'lost'"),
        1
    );
}

pub(super) fn case_an_unfinished_migration_holds_back_everything_else<H: Harness>(h: &mut H) {
    if !transactional::<H>() {
        return;
    }

    let left = stopped_at_two(h);
    let entries = entries::<H>(three_parts);
    let whole = catalog(&entries);
    let changed = self::entries::<H>(two_parts_changed);
    let changed = catalog(&changed);
    let is_left =
        |blocker: &Blocker| matches!(blocker, Blocker::Unfinished(other) if *other == left);

    assert_eq!((left.version.as_str(), left.parts), ("2", 1));
    assert_eq!(history(h), ["1"]);
    assert!(!h.table_exists("made_2"), "the failed part rolled back");
    assert!(!h.table_exists("final"), "nothing later ran");

    let status = wait!(h, whole.status(h.connect())).expect("status");

    assert_eq!(status.unfinished.as_ref(), Some(&left));
    assert!(status.blockers.is_empty(), "{:?}", status.blockers);

    let plan = wait!(h, whole.plan(h.connect())).expect("plan");

    assert_eq!(
        (plan.steps[0].committed, &plan.steps[0].transactions[..]),
        (1, &[1, 1][..])
    );

    let refused = blocked(wait!(h, whole.apply_with(h.connect(), &through("1"))));

    assert!(matches!(&refused[..], [one] if is_left(one)), "{refused:?}");

    let refused = blocked(wait!(h, changed.apply(h.connect())));

    assert!(
        matches!(&refused[..], [Blocker::Changed { version: other, .. }, one] if *other == version("2") && is_left(one)),
        "{refused:?}"
    );

    let refused = blocked(wait!(h, whole.revert(h.connect(), RevertTarget::Last(1))));

    assert!(refused.iter().any(is_left), "{refused:?}");
    assert_eq!(
        h.count("SELECT count(*) FROM _rupa_migrations WHERE kind = 'up'"),
        2,
        "no refusal journals an attempt"
    );
}

pub(super) fn case_a_completed_recovery_ends_an_unfinished_migration<H: Harness>(h: &mut H) {
    if !transactional::<H>() {
        return;
    }

    let first = stopped_at_two(h);
    let entries = entries::<H>(three_parts);
    let whole = catalog(&entries);
    let left = unfinished(wait!(h, whole.apply(h.connect())));
    let changed = self::entries::<H>(two_parts_changed);
    let completed =
        |attempt| Recovery::new(RecoveryAction::Completed(attempt), "ran the rest by hand");

    assert!(left.attempt > first.attempt);
    assert!(
        matches!(
            wait!(h, whole.recover(h.connect(), &completed(first.attempt))),
            Err(Error::Recovery(RecoveryError::Resolved(attempt))) if attempt == first.attempt
        ),
        "only the newest attempt is unresolved"
    );
    assert!(matches!(
        wait!(
            h,
            catalog(&changed).recover(h.connect(), &completed(left.attempt))
        ),
        Err(Error::Recovery(RecoveryError::Changed { .. }))
    ));

    wait!(h, whole.recover(h.connect(), &completed(left.attempt))).expect("it is recorded");

    let status = wait!(h, whole.status(h.connect())).expect("status");

    assert_eq!(status.unfinished, None);
    assert_eq!(status.history[1].provenance, Provenance::Recovered);

    let report = wait!(h, whole.apply(h.connect())).expect("the later migration runs");

    assert_eq!(versions(&report), ["3"]);
    assert!(!h.table_exists("made_2"), "no part ran again");
}

pub(super) fn case_a_restored_recovery_starts_an_unfinished_migration_over<H: Harness>(h: &mut H) {
    if !transactional::<H>() {
        return;
    }

    let left = stopped_at_two(h);
    let changed = entries::<H>(two_parts_changed);
    let changed = catalog(&changed);
    let restored = Recovery::new(RecoveryAction::Restored(left.attempt), "undid part 1");

    h.execute("DROP TABLE made_1");
    h.execute("DELETE FROM log");
    h.execute("CREATE TABLE source_2 (id INTEGER)");
    wait!(h, changed.recover(h.connect(), &restored)).expect("it is recorded");

    let status = wait!(h, changed.status(h.connect())).expect("status");

    assert_eq!(status.unfinished, None);

    let report = wait!(h, changed.apply(h.connect())).expect("another plan may run now");

    assert_eq!(versions(&report), ["2", "3"]);
    assert_eq!(h.count("SELECT count(*) FROM log"), 2, "both parts ran");
}

/// The parts of an installation that was undone don't count for the next one.
pub(super) fn case_an_undone_migration_in_parts_runs_from_its_first_part<H: Harness>(h: &mut H) {
    if !transactional::<H>() {
        return;
    }

    let entries = [
        Planned(UndonePlans(
            planned::<H>("1"),
            || Plan::new().sql(CONTROL),
            || Plan::new().sql("DROP TABLE log"),
        )),
        Planned(UndonePlans(
            planned::<H>("2"),
            three_parts,
            undo_three_parts,
        )),
    ];
    let whole = catalog(&entries);

    wait!(h, whole.apply(h.connect())).expect("every part runs");
    wait!(h, whole.revert(h.connect(), RevertTarget::Last(1))).expect("all parts are undone");

    let status = wait!(h, whole.status(h.connect())).expect("status");

    assert_eq!(status.unfinished, None, "the old parts are settled");

    h.execute("DROP TABLE source_2");

    let left = unfinished(wait!(h, whole.apply(h.connect())));

    assert_eq!(left.parts, 1, "only the new part 1 counts");

    h.execute("CREATE TABLE source_2 (id INTEGER)");
    wait!(h, whole.apply(h.connect())).expect("it continues with part 2");

    assert_eq!(h.count("SELECT count(*) FROM log"), 3);
}

/// The journal is as the version before parts created and wrote it: a snapshot
/// with what it covers, an installation, and an attempt that rolled back.
pub(super) fn case_a_journal_from_before_parts_takes_them<H: Harness>(h: &mut H) {
    if !transactional::<H>() {
        return;
    }

    let entries = [
        PlanOrSql::Sql(Planned(sql("1", CONTROL, policy::<H>()))),
        PlanOrSql::Plan(Planned(Plans(planned_snapshot::<H>("1"), || {
            Plan::new().sql(CONTROL)
        }))),
        PlanOrSql::Sql(Planned(sql("2", FINAL, policy::<H>()))),
        PlanOrSql::Plan(Planned(Plans(planned::<H>("3"), three_parts))),
    ];
    let whole = catalog(&entries);
    let sqlite = dialect(h) == DialectId::Sqlite;
    let checksum = |text: &str, kind: MigrationKind| {
        let checksum = whole
            .entries()
            .find(|entry| entry.version == version(text) && entry.metadata.kind == kind)
            .expect("a catalog entry")
            .checksum_for(dialect(h));

        if sqlite {
            format!("X'{checksum}'")
        } else {
            format!("decode('{checksum}', 'hex')")
        }
    };
    let snapshot = checksum("1", MigrationKind::Snapshot);
    let covered = checksum("1", MigrationKind::Incremental);
    let installed = checksum("2", MigrationKind::Incremental);
    let journal = if sqlite {
        SQLITE_JOURNAL
    } else {
        POSTGRES_JOURNAL
    };

    h.execute(CONTROL);
    h.execute(FINAL);
    h.execute(journal);
    h.execute(&format!(
        "INSERT INTO _rupa_migrations (kind, schema_version, stream, scheme, checksum_format)
             VALUES ('init', 1, 'primary', 'numbered', 'rupa-artifact-v1/sha256');
         INSERT INTO _rupa_migrations (kind, version, checksum, policy, status)
             VALUES ('snapshot', '1', {snapshot}, 'transactional', 'applied');
         INSERT INTO _rupa_migrations (kind, version, checksum, covered_by)
             VALUES ('covered', '1', {covered}, 2);
         INSERT INTO _rupa_migrations (kind, version, checksum, policy, status)
             VALUES ('up', '2', {installed}, 'transactional', 'applied'),
                    ('up', '3', {installed}, 'transactional', 'rolled_back');"
    ));

    let status = wait!(h, whole.status(h.connect())).expect("status reads the old rows");

    assert!(status.blockers.is_empty(), "{:?}", status.blockers);
    assert_eq!(status.unfinished, None);
    assert_eq!(status.coverage.expect("the claim").members.len(), 1);

    h.execute("DROP TABLE source_2");

    let left = unfinished(wait!(h, whole.apply(h.connect())));

    assert_eq!((left.version.as_str(), left.parts), ("3", 1));

    h.execute("CREATE TABLE source_2 (id INTEGER)");

    let report = wait!(h, whole.apply(h.connect())).expect("it continues");

    assert_eq!(versions(&report), ["3"]);
    assert_eq!(h.count("SELECT count(*) FROM log"), 3);
}

/// Outside a transaction a commit does nothing: no part is journaled, and a
/// body that fails is as uncertain as without one. It is MySQL's only policy.
pub(super) fn case_commits_change_nothing_outside_a_transaction<H: Harness>(h: &mut H) {
    if !supports::<H>(Policy::NonTransactional) {
        return;
    }

    let outside = Policy::NonTransactional;
    let entries = [
        PlanOrSql::Sql(Planned(sql("1", PLAIN_CONTROL, outside))),
        PlanOrSql::Plan(Planned(Plans(planned_with("2", outside), three_parts))),
    ];
    let whole = catalog(&entries);

    for fails in [false, true] {
        h.reset();
        wait!(h, whole.apply_with(h.connect(), &through("1"))).expect("the control tables");

        if fails {
            h.execute("DROP TABLE source_2");
        }

        let result = wait!(h, whole.apply(h.connect()));
        let status = wait!(h, whole.status(h.connect())).expect("status");

        assert_eq!(
            h.count("SELECT count(*) FROM _rupa_migrations WHERE kind = 'covered'"),
            0,
            "no part is journaled"
        );
        assert_eq!(status.unfinished, None);

        if fails {
            assert!(
                matches!(&result, Err(RunError::Migration { cleanup, report, .. })
                    if matches!(cleanup[..], [Error::Uncertain(_)]) && report.unfinished.is_none()),
                "{result:?}"
            );
            assert!(matches!(status.blockers[..], [Blocker::Unresolved(_)]));
        } else {
            assert_eq!(versions(&result.expect("it applies")), ["2"]);
            assert_eq!(h.count("SELECT count(*) FROM log"), 3);
        }
    }
}
