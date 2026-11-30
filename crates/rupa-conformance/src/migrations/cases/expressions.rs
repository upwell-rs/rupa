use rupa::migrate::{
    Adoption, Blocker, Error, LoweringPanicked, Plan, Planned, Recovery, RecoveryAction,
    RevertTarget, RunError, ValidationError,
};
use rupa::sql::{ExprRefusal, IndexRefusal, SchemaError};
use rupa::{DialectId, Relation};

use super::support::{accounts, add, dialect, planned, refused_at_preflight, version};
use super::{Adopt, Harness, Inspect, Recover, Revert, Session, catalog};
use crate::migrations::fixture::{
    Account, Author, Plans, create_accounts_folded, create_accounts_folded_changed_on,
    create_accounts_folded_panicking_on, create_accounts_indexed_by_a_foreign_column,
    create_accounts_indexed_by_a_same_named_foreign_column,
    create_accounts_indexed_by_a_volatile_function, create_accounts_indexed_by_an_aggregate,
    create_accounts_with_expression_indexes, create_accounts_with_float_expression,
    create_accounts_with_partial_index, create_accounts_with_text_expression,
};

/// A unique index over an expression enforces on every engine: the
/// lowercased email on all of them, and an arithmetic expression whose
/// duplicates the plain column would not collide on.
pub(super) fn case_expression_unique_indexes_enforce_on_every_engine<H: Harness>(h: &mut H) {
    let entries = [Planned(Plans(
        planned::<H>("1"),
        create_accounts_with_expression_indexes,
    ))];

    wait!(h, h.connect().apply(&catalog(&entries))).expect("expression indexes apply");

    assert!(add(h, "Ada@example.com", "ada", 1, None));
    assert!(
        !add(h, "ada@example.com", "ada2", 2, None),
        "emails differing only in case collide under lower(email)"
    );
    assert!(
        !add(h, "grace@example.com", "grace", 11, None),
        "buckets 1 and 11 collide under bucket % 10"
    );
    assert!(add(h, "grace@example.com", "grace", 12, None));
    assert_eq!(accounts(h), 2);
}

/// An expression of unbounded text is indexed on PostgreSQL and SQLite and
/// enforces there. MySQL cannot, and says so at preflight.
pub(super) fn case_text_expression_indexes_work_or_fail_typed_before_acquisition<H: Harness>(
    h: &mut H,
) {
    if dialect(h) == DialectId::MySql {
        let error = refused_at_preflight(h, create_accounts_with_text_expression);

        assert!(
            matches!(
                error,
                SchemaError::Index {
                    index: "accounts_nick_lower",
                    dialect: DialectId::MySql,
                    reason: IndexRefusal::UnboundedExpr { .. },
                }
            ),
            "{error:?}"
        );

        let message = error.to_string();

        assert!(
            message.contains("`VarChar<N>` inputs") && message.contains(".cast::<VarChar<N>>()"),
            "the refusal names both remedies: {message}"
        );

        return;
    }

    let entries = [Planned(Plans(
        planned::<H>("1"),
        create_accounts_with_text_expression,
    ))];

    wait!(h, h.connect().apply(&catalog(&entries))).expect("a text expression index applies");

    assert!(add(h, "ada@example.com", "Ada", 1, None));
    assert!(
        !add(h, "grace@example.com", "ada", 2, None),
        "nicknames differing only in case collide under lower(nick)"
    );
    assert_eq!(accounts(h), 1);
}

/// A partial index applies on PostgreSQL and SQLite and only constrains the
/// rows it covers. MySQL has none, and refuses at preflight.
pub(super) fn case_partial_indexes_work_or_fail_typed_before_acquisition<H: Harness>(h: &mut H) {
    if dialect(h) == DialectId::MySql {
        let error = refused_at_preflight(h, create_accounts_with_partial_index);

        assert!(
            matches!(
                error,
                SchemaError::Index {
                    index: "accounts_open_bucket",
                    dialect: DialectId::MySql,
                    reason: IndexRefusal::Partial,
                }
            ),
            "{error:?}"
        );

        return;
    }

    let entries = [Planned(Plans(
        planned::<H>("1"),
        create_accounts_with_partial_index,
    ))];

    wait!(h, h.connect().apply(&catalog(&entries))).expect("a partial index applies");

    assert!(add(h, "a@example.com", "a", 1, None));
    assert!(add(h, "b@example.com", "b", 1, Some(100)));
    assert!(add(h, "c@example.com", "c", 1, Some(200)));
    assert!(
        !add(h, "d@example.com", "d", 1, None),
        "two open accounts share a bucket"
    );
    assert!(add(h, "e@example.com", "e", 2, None));
    assert_eq!(accounts(h), 4);
}

/// What DDL cannot hold fails typed at preflight on every engine, before
/// anything is acquired or created.
pub(super) fn case_expressions_ddl_cannot_hold_fail_typed_before_acquisition<H: Harness>(
    h: &mut H,
) {
    let dialect = dialect(h);

    for (plan, object, reason) in [
        (
            create_accounts_indexed_by_an_aggregate as fn() -> rupa::migrate::Plan,
            "accounts_counted",
            ExprRefusal::Aggregate { function: "count" },
        ),
        (
            create_accounts_indexed_by_a_volatile_function,
            "accounts_clock",
            ExprRefusal::Volatile {
                function: "current_timestamp",
            },
        ),
        (
            create_accounts_indexed_by_a_foreign_column,
            "accounts_foreign",
            ExprRefusal::Column {
                column: "name",
                table: Some(<Author as Relation>::TABLE),
                expected: <Account as Relation>::TABLE,
            },
        ),
        (
            create_accounts_indexed_by_a_same_named_foreign_column,
            "accounts_same_name",
            ExprRefusal::Column {
                column: "id",
                table: Some(<Author as Relation>::TABLE),
                expected: <Account as Relation>::TABLE,
            },
        ),
    ] {
        assert_eq!(
            refused_at_preflight(h, plan),
            SchemaError::Expression {
                object,
                dialect,
                reason,
            }
        );
    }
}

/// A float literal stays a float: `bucket / 2.0` keeps buckets 4 and 5
/// apart, as it would not if the literal were written as the integer `2`.
pub(super) fn case_float_literals_in_index_expressions_stay_floats<H: Harness>(h: &mut H) {
    let entries = [Planned(Plans(
        planned::<H>("1"),
        create_accounts_with_float_expression,
    ))];

    wait!(h, h.connect().apply(&catalog(&entries))).expect("a float expression index applies");

    assert!(add(h, "a@example.com", "a", 4, None));
    assert!(add(h, "b@example.com", "b", 5, None));
    assert!(
        !add(h, "c@example.com", "c", 4, None),
        "the same bucket still collides"
    );
    assert_eq!(accounts(h), 2);
}

/// A DSL call's checksum covers its lowering on the target only. A catalog
/// rebuilt with an unrelated dialect's lowering of an applied call changed
/// reports nothing changed and applies further migrations; changing the
/// target's own lowering reports the artifact changed.
pub(super) fn case_another_dialects_lowering_never_changes_an_applied_checksum<H: Harness>(
    h: &mut H,
) {
    let target = dialect(h);
    let unrelated = match target {
        DialectId::Sqlite => DialectId::Postgres,
        _ => DialectId::Sqlite,
    };
    let later = || Plan::new().sql("CREATE TABLE folded_later (id INTEGER)");
    let applied = [Planned(Plans(planned::<H>("1"), create_accounts_folded))];
    let rebuilt = [
        Planned(Plans(
            planned::<H>("1"),
            create_accounts_folded_changed_on(unrelated),
        )),
        Planned(Plans(planned::<H>("2"), later)),
    ];
    let retargeted = [
        Planned(Plans(
            planned::<H>("1"),
            create_accounts_folded_changed_on(target),
        )),
        Planned(Plans(planned::<H>("2"), later)),
    ];
    let rebuilt = catalog(&rebuilt);
    let retargeted = catalog(&retargeted);

    wait!(h, h.connect().apply(&catalog(&applied))).expect("the folded index applies");

    let status = wait!(h, rebuilt.status(h.connect())).expect("status of the rebuilt catalog");

    assert!(status.blockers.is_empty(), "{:?}", status.blockers);
    assert_eq!(
        status
            .pending
            .iter()
            .map(|entry| entry.version.to_string())
            .collect::<Vec<_>>(),
        ["2"]
    );

    let report = wait!(h, h.connect().apply(&rebuilt)).expect("further migrations apply");

    assert_eq!(
        report
            .applied
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        ["2"]
    );
    assert!(h.table_exists("folded_later"));
    assert!(add(h, "Ada@example.com", "ada", 1, None));
    assert!(
        !add(h, "ada@example.com", "ada2", 2, None),
        "the applied index still folds case"
    );

    let changed =
        wait!(h, retargeted.status(h.connect())).expect("status of the retargeted catalog");

    assert!(
        matches!(
            changed.blockers.as_slice(),
            [Blocker::Changed { version, .. }] if version.to_string() == "1"
        ),
        "{:?}",
        changed.blockers
    );
}

/// Whether `error` is the typed failure of a lowering that panicked.
fn panicked<E: std::error::Error>(error: &Error<E>, expected: LoweringPanicked) -> bool {
    matches!(error, Error::Validation(ValidationError::Lowering(found)) if *found == expected)
}

/// Whether a run was refused with the typed failure of a lowering that
/// panicked.
fn run_panicked<T, E: std::error::Error, M: std::error::Error, R: std::fmt::Debug>(
    result: &Result<T, RunError<E, M, R>>,
    expected: LoweringPanicked,
) -> bool {
    matches!(result, Err(RunError::Infrastructure { source, .. }) if panicked(source, expected))
}

/// A DSL lowering that panics on the target's dialect makes every session
/// command fail with a typed error naming the artifact and the dialect,
/// before it touches the target.
pub(super) fn case_a_lowering_panicking_on_the_target_is_a_typed_error<H: Harness>(h: &mut H) {
    let target = dialect(h);
    let expected = LoweringPanicked {
        version: version("1"),
        dialect: target,
    };
    let entries = [Planned(Plans(
        planned::<H>("1"),
        create_accounts_folded_panicking_on(target),
    ))];
    let broken = catalog(&entries);

    let status = wait!(h, broken.status(h.connect()));
    let plan = wait!(h, broken.plan(h.connect()));
    let revert_plan = wait!(h, broken.revert_plan(h.connect(), RevertTarget::Last(1)));
    let applied = wait!(h, h.connect().apply(&broken));
    let reverted = wait!(h, broken.revert(h.connect(), RevertTarget::Last(1)));
    let adopted = wait!(
        h,
        broken.adopt(h.connect(), &Adoption::new(version("1"), "assert it"))
    );
    let recovered = wait!(
        h,
        broken.recover(
            h.connect(),
            &Recovery::new(RecoveryAction::Completed(1), "assert it")
        )
    );

    assert!(
        status
            .as_ref()
            .is_err_and(|error| panicked(error, expected)),
        "{status:?}"
    );
    assert!(
        plan.as_ref().is_err_and(|error| panicked(error, expected)),
        "{plan:?}"
    );
    assert!(
        revert_plan
            .as_ref()
            .is_err_and(|error| panicked(error, expected)),
        "{revert_plan:?}"
    );
    assert!(run_panicked(&applied, expected), "{applied:?}");
    assert!(run_panicked(&reverted, expected), "{reverted:?}");
    assert!(
        adopted
            .as_ref()
            .is_err_and(|error| panicked(error, expected)),
        "{adopted:?}"
    );
    assert!(
        recovered
            .as_ref()
            .is_err_and(|error| panicked(error, expected)),
        "{recovered:?}"
    );
    assert!(
        !h.table_exists("_rupa_migrations"),
        "nothing touched the target"
    );
    assert!(!h.table_exists("accounts"));
}
