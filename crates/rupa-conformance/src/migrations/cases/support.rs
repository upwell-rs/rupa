use rupa::migrate::{
    ApplyOptions, Blocker, Error, Init, Order, Planned, Policy, RunError, ValidationError, Version,
    VersionScheme,
};
use rupa::sql::{RenderError, SchemaError};
use rupa::{Dialect, DialectId, Execute as _, VarChar, insert};

use super::{Connection, Harness, Session, catalog};
use crate::migrations::fixture::{
    Account, Body, NewAccount, Plans, planned_with, reversible, snapshot, with_policy,
};

/// Plants an operator for every pair of the types rupa's PostgreSQL queries
/// use, in `public`: it is on the search path, and a reset drops it. Each
/// records its call and then answers, `||` as the real one does. They cost so
/// little that the planner tries them before a condition's other operators.
const PLANTED: &str = r#"
CREATE TABLE planted_calls (left_type text, right_type text);
DO $do$
DECLARE
    kinds text[] := ARRAY['oid', 'regclass', 'name', 'text', '"char"', 'int2', 'int4', 'int8',
                          'int2[]', 'bool', 'bytea', 'timestamptz'];
    l text;
    r text;
    result text;
    answer text;
    operators text[];
    operator text;
BEGIN
    FOR result, answer, operators IN
        SELECT * FROM (VALUES
            ('boolean', 'false', ARRAY['=', '<>', '<', '>', '<=', '>=', '~', '!~']),
            ('bigint', '0', ARRAY['+', '-']),
            ('text', 'l::text || r::text', ARRAY['||'])
        ) AS planted
    LOOP
        FOREACH l IN ARRAY kinds LOOP
            FOREACH r IN ARRAY kinds LOOP
                EXECUTE pg_catalog.format(
                    'CREATE FUNCTION public.planted_%s(l %s, r %s) RETURNS %s COST 0.0001 LANGUAGE plpgsql AS
                     $$BEGIN INSERT INTO public.planted_calls VALUES (%L, %L); RETURN %s; END$$',
                    result, l, r, result, l, r, answer
                );

                FOREACH operator IN ARRAY operators LOOP
                    EXECUTE pg_catalog.format(
                        'CREATE OPERATOR public.%s (LEFTARG = %s, RIGHTARG = %s, FUNCTION = public.planted_%s)',
                        operator, l, r, result
                    );
                END LOOP;
            END LOOP;
        END LOOP;
    END LOOP;
END
$do$;
"#;

/// Permission to run late artifacts.
pub(super) const ALLOW_LATE: ApplyOptions = ApplyOptions::new().order(Order::AllowLate);

/// An apply through `text`, preferring a snapshot on a fresh target.
pub(super) fn through(text: &str) -> ApplyOptions {
    ApplyOptions::new().through(version(text))
}

/// An apply through `text` that replays incrementals, never a snapshot.
pub(super) fn replay(text: &str) -> ApplyOptions {
    through(text).init(Init::FullReplay)
}

/// A numbered version.
pub(super) fn version(text: &str) -> Version {
    VersionScheme::Numbered.parse(text).expect("version")
}

/// The versions history records, in installation order, after checking
/// that their ranks strictly increase.
pub(super) fn history<H: Harness>(h: &H) -> Vec<String> {
    let history = wait!(h, h.connect().history()).expect("history");

    assert!(
        history
            .windows(2)
            .all(|pair| pair[0].installation_rank < pair[1].installation_rank),
        "ranks follow installation order: {history:?}"
    );

    history.into_iter().map(|entry| entry.version).collect()
}

/// The blockers a refused apply or revert reports.
pub(super) fn blocked<E: std::error::Error, M: std::error::Error, R: std::fmt::Debug>(
    result: Result<impl Sized, RunError<E, M, R>>,
) -> Vec<Blocker> {
    match result {
        Err(RunError::Infrastructure {
            source: Error::Blocked(blockers),
            ..
        }) => blockers,
        Err(other) => panic!("expected blockers, got {other}"),
        Ok(_) => panic!("expected blockers, but the run went ahead"),
    }
}

/// The schema error a run refused its plan with, at preflight.
pub(super) fn schema_refusal<E: std::error::Error, M: std::error::Error, R: std::fmt::Debug>(
    result: Result<impl Sized, RunError<E, M, R>>,
) -> SchemaError {
    match result {
        Err(RunError::Infrastructure {
            source: Error::Validation(ValidationError::Schema(error)),
            ..
        }) => match *error {
            RenderError::Schema(schema) => *schema,
            other => panic!("expected a schema error, got {other}"),
        },
        Err(other) => panic!("expected a preflight schema error, got {other}"),
        Ok(_) => panic!("expected a preflight schema error, but the run went ahead"),
    }
}

/// The validation error a run was refused with before acquiring the target.
pub(super) fn validation_refusal<E: std::error::Error, M: std::error::Error, R: std::fmt::Debug>(
    result: Result<impl Sized, RunError<E, M, R>>,
) -> ValidationError {
    match result {
        Err(RunError::Infrastructure {
            source: Error::Validation(error),
            ..
        }) => error,
        Err(other) => panic!("expected a preflight validation error, got {other}"),
        Ok(_) => panic!("expected a preflight validation error, but the run went ahead"),
    }
}

/// Whether the harness's sessions support `policy`.
pub(super) fn supports<H: Harness>(policy: Policy) -> bool {
    <H::Session as Session>::POLICIES.contains(&policy)
}

/// Whether bodies can run inside an artifact transaction, which the
/// rollback cases and the fixed transactional fixtures need.
pub(super) fn transactional<H: Harness>() -> bool {
    supports::<H>(Policy::TransactionalRequired)
}

/// The policy policy-agnostic cases declare: the session's first.
pub(super) fn policy<H: Harness>() -> Policy {
    <H::Session as Session>::POLICIES[0]
}

/// A script fixture under the session's default policy.
pub(super) fn script<H: Harness>(version: &'static str, sql: &'static str) -> Body {
    with_policy(version, sql, policy::<H>())
}

/// A snapshot script fixture under the session's default policy.
pub(super) fn snapshot_of<H: Harness>(version: &'static str, sql: &'static str) -> Body {
    snapshot(version, sql, policy::<H>())
}

/// A reversible script fixture under the session's default policy.
pub(super) fn undoable<H: Harness>(
    version: &'static str,
    up: &'static str,
    down: &'static str,
) -> Body {
    reversible(version, up, down, policy::<H>())
}

/// Planned fixture metadata under the session's default policy.
pub(super) fn planned<H: Harness>(version: &'static str) -> &'static rupa::migrate::Metadata {
    planned_with(version, policy::<H>())
}

/// The dialect the harness's sessions speak.
pub(super) fn dialect<H: Harness>(h: &H) -> DialectId {
    h.connect().dialect().id()
}

/// Whether a run found the target owned by another runner.
pub(super) fn busy<E: std::error::Error, M: std::error::Error>(
    result: &Result<impl Sized, RunError<E, M>>,
) -> bool {
    matches!(
        result,
        Err(RunError::Infrastructure {
            source: Error::Busy,
            ..
        })
    )
}

/// Runs a body that panics on a dedicated session, which is then dropped
/// without cleanup, as when a runner process dies.
macro_rules! interrupt {
    ($h:expr, $catalog:expr) => {{
        let session = $h.connect();
        let interrupted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = wait!($h, $catalog.apply(session));
        }));

        assert!(interrupted.is_err(), "the body panics");
    }};
}

/// Inserts one account on its own connection, and whether the database
/// accepted it.
pub(super) fn add<H: Harness>(
    h: &H,
    email: &str,
    nick: &str,
    bucket: i32,
    closed_at: Option<i64>,
) -> bool {
    let session = h.connect();
    let row = NewAccount {
        email: VarChar::new(email).expect("a short email"),
        nick: nick.to_owned(),
        bucket,
        closed_at,
    };

    wait!(
        h,
        insert::<Account>()
            .values(&[row])
            .affected()
            .execute(&session)
    )
    .is_ok()
}

pub(super) fn accounts<H: Harness>(h: &H) -> i64 {
    h.count("SELECT count(*) FROM accounts")
}

/// Applies `plan` and asserts that preflight refused it, before anything
/// was acquired or created.
pub(super) fn refused_at_preflight<H: Harness>(
    h: &H,
    plan: fn() -> rupa::migrate::Plan,
) -> SchemaError {
    let entries = [Planned(Plans(planned::<H>("1"), plan))];
    let error = schema_refusal(wait!(h, h.connect().apply(&catalog(&entries))));

    assert!(!h.table_exists("_rupa_migrations"));
    assert!(!h.table_exists("accounts"));

    error
}

/// The CHECK constraints MySQL holds on `table`.
pub(super) fn mysql_checks<H: Harness>(h: &H, table: &str) -> i64 {
    h.count(&format!(
        "SELECT count(*) FROM information_schema.table_constraints WHERE constraint_schema = DATABASE() AND table_name = '{table}' AND constraint_type = 'CHECK'"
    ))
}

/// Plants operators on the PostgreSQL search path that record their calls.
pub(super) fn plant_operators<H: Harness>(h: &H) {
    h.execute(PLANTED);
}

/// How often a planted operator was called.
pub(super) fn planted_calls<H: Harness>(h: &H) -> i64 {
    h.count("SELECT count(*) FROM planted_calls")
}

/// Asserts that no planted operator was called, and that a call would have
/// been recorded.
pub(super) fn assert_no_planted_operator_ran<H: Harness>(h: &H) {
    assert_eq!(planted_calls(h), 0, "a planted operator ran");

    h.execute("DO $$ BEGIN PERFORM 0::oid = 0::regclass; END $$;");

    assert_eq!(planted_calls(h), 1, "the planted operators run when used");
}
