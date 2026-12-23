use std::time::Duration;

use rupa::DialectId;
use rupa::migrate::{Adoption, Error, Policy, Recovery, RecoveryAction, RevertTarget, RunError};

use super::support::{dialect, script, through, undoable, version};
use super::{Adopt, Apply, Harness, Inspect, Recover, Revert, catalog, versions};
use crate::migrations::fixture::with_policy;
use crate::planted::{Operands, PLANTED_CALLS};

/// The types rupa's PostgreSQL catalog queries use, each pair of which gets
/// a planted operator in `public`: it is on the search path, and a reset
/// drops it.
const CATALOG_OPERANDS: Operands<'static> = Operands(&[
    "oid",
    "regclass",
    "name",
    "text",
    "\"char\"",
    "int2",
    "int4",
    "int8",
    "int2[]",
    "bool",
    "bytea",
    "timestamptz",
]);

/// A statement that compares `oid` with `regclass` by a bare `=`, which
/// takes a planted operator.
pub(super) const CATALOG_PROBE: &str = "DO $$ BEGIN PERFORM 0::oid = 0::regclass; END $$;";

/// Plants operators on the PostgreSQL search path that record their calls.
pub(super) fn plant_operators<H: Harness>(h: &H) {
    h.execute(&CATALOG_OPERANDS.plant());
}

/// How often a planted operator was called.
pub(super) fn planted_calls<H: Harness>(h: &H) -> i64 {
    h.count(PLANTED_CALLS)
}

/// Asserts that no planted operator was called, and that running `probe`,
/// a statement that compares with a bare operator, records a call.
pub(super) fn assert_no_planted_operator_ran<H: Harness>(h: &H, probe: &str) {
    assert_eq!(planted_calls(h), 0, "a planted operator ran");

    h.execute(probe);

    assert!(planted_calls(h) > 0, "the planted operators run when used");
}

/// PostgreSQL only: no journal statement uses an operator another schema of
/// the search path declares for the types it compares or joins, whether a run
/// adopts, applies, fails, reverts, recovers or inspects.
pub(super) fn case_the_journal_runs_no_planted_operator<H: Harness>(h: &mut H) {
    if dialect(h) != DialectId::Postgres {
        return;
    }

    let limit = Duration::from_secs(10);
    let entries = [
        script::<H>("1", "CREATE TABLE adopted (id INTEGER);"),
        undoable::<H>("2", "CREATE TABLE kept (id INTEGER);", "DROP TABLE kept;"),
        script::<H>("3", "INSERT INTO absent VALUES (1);"),
    ];
    let uncertain = [
        entries[0],
        entries[1],
        with_policy(
            "3",
            "CREATE TABLE partial (id INTEGER); INSERT INTO absent VALUES (1);",
            Policy::NonTransactional,
        ),
    ];
    let (entries, uncertain) = (catalog(&entries), catalog(&uncertain));

    plant_operators(h);

    wait!(
        h,
        entries.adopt(h.connect(), &Adoption::new(version("1"), "made by hand"))
    )
    .expect("the target is adopted");

    let bounded = h.bounded(limit, limit).unwrap_or_else(|| h.connect());
    let report = wait!(h, entries.apply_with(bounded, &through("2"))).expect("2 is applied");

    assert_eq!(versions(&report), ["2"]);

    wait!(
        h,
        entries.revert(h.connect(), RevertTarget::To(version("1")))
    )
    .expect("2 is reverted");

    assert!(matches!(
        wait!(h, entries.apply(h.connect())),
        Err(RunError::Migration { cleanup, .. }) if cleanup.is_empty()
    ));

    let attempt = match wait!(h, uncertain.apply(h.connect())) {
        Err(RunError::Migration { cleanup, .. }) => match cleanup.as_slice() {
            [Error::Uncertain(attempt)] => *attempt,
            other => panic!("the failed body is uncertain: {other:?}"),
        },
        other => panic!("the body fails: {other:?}"),
    };

    let restored = Recovery::new(RecoveryAction::Restored(attempt), "nothing is left of it");

    wait!(h, uncertain.recover(h.connect(), &restored)).expect("the attempt is restored");

    assert_eq!(
        planted_calls(h),
        0,
        "changing the journal ran a planted operator"
    );

    let status = wait!(h, entries.status(h.connect())).expect("the journal is inspected");

    assert_eq!(status.history.len(), 1);
    assert_no_planted_operator_ran(h, CATALOG_PROBE);
}
