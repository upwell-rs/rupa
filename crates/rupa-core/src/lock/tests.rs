use bytes::Bytes;

use super::*;
use crate::dialect::DialectId;
use crate::ir::{Statement, TxOptions, TxStatement};
use crate::row::ValueRows;

const STACK: LockNamespace = LockNamespace::new("stack");

/// A driver's error: the database refused the statement, or its answer
/// was lost on the way.
#[derive(Clone, Debug, thiserror::Error)]
enum Fake {
    #[error("refused")]
    Refused,
    #[error("lost")]
    Lost,
    #[error(transparent)]
    Tx(#[from] TxError),
    #[error(transparent)]
    Result(#[from] ResultError),
}

impl crate::exec::ExecError for Fake {
    fn result_error(&self) -> Option<&ResultError> {
        match self {
            Fake::Result(e) => Some(e),
            _ => None,
        }
    }

    fn outcome_unknown(&self) -> bool {
        matches!(self, Fake::Lost)
    }
}

fn rows(value: Value) -> Result<Outcome, Fake> {
    Ok(Outcome::Rows(Box::new(ValueRows::new(vec![vec![value]]))))
}

fn tx_acquire(key: LockKey) -> Statement {
    Statement::Lock(acquire_statement(key, LockScope::Transaction, LockWait::Block).expect("fits"))
}

fn owed(state: &LockState) -> Vec<LockKey> {
    std::iter::from_fn(|| {
        let owed = state.take()?;
        let key = owed.key();

        owed.sent();

        Some(key)
    })
    .collect()
}

#[test]
fn fnv1a64_matches_the_published_vectors() {
    assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
    assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
    assert_eq!(fnv1a64(b"foobar"), 0x8594_4171_f739_67e8);
}

/// Other services compute these keys; they must never change.
#[test]
fn keys_hash_to_pinned_engine_keys() {
    let cases: [(LockKey, u64, (i32, i32), &str); 4] = [
        (
            STACK.key(42),
            0xefaa_de46_aa83_eb0b,
            (-274_014_650, -1_434_195_189),
            "stack:efaade46aa83eb0b",
        ),
        (
            STACK.key(-7_i32),
            0xef56_5146_aa3c_6e75,
            (-279_555_770, -1_438_880_139),
            "stack:ef565146aa3c6e75",
        ),
        (
            LockNamespace::new("billing.invoice").key("2026-11"),
            0x3750_9310_f9da_755a,
            (928_027_408, -103_123_622),
            "billing.invoice:37509310f9da755a",
        ),
        (
            LockNamespace::new("_app").key(""),
            0x1a2f_37f1_6345_449f,
            (439_302_129, 1_665_483_935),
            "_app:1a2f37f16345449f",
        ),
    ];

    for (key, hash, pg, mysql) in cases {
        assert_eq!(key.hash(), hash, "{key}");
        assert_eq!(key.pg_keys(), pg, "{key}");
        assert_eq!(key.mysql_name(), mysql, "{key}");
    }
}

#[test]
fn key_hash_is_fnv1a64_of_namespace_nul_value() {
    let key = STACK.key("abc");

    assert_eq!(key.hash(), fnv1a64(b"stack\0abc"));
}

#[test]
fn values_hash_as_their_text() {
    assert_eq!(STACK.key(42_u8), STACK.key("42"));
    assert_eq!(STACK.key(42_i64), STACK.key(String::from("42")));
    assert_eq!(STACK.key(-1_i16), STACK.key("-1"));
    assert_eq!(STACK.key(b"42".as_slice()), STACK.key("42"));
    assert_eq!(STACK.key(Bytes::from_static(b"42")), STACK.key("42"));
    assert_ne!(STACK.key(42), LockNamespace::new("stacks").key(42));
    assert_ne!(
        LockNamespace::new("ab").key("c"),
        LockNamespace::new("a").key("bc"),
        "the zero byte separates namespace and value"
    );
}

#[test]
fn bytes_hash_as_a_vec_of_the_same_bytes() {
    let bytes = [0, 255, 7, 0];

    assert_eq!(
        STACK.key(Bytes::copy_from_slice(&bytes)),
        STACK.key(bytes.to_vec())
    );
    assert_ne!(
        STACK.key(Bytes::from_static(b"a")),
        STACK.key(Bytes::from_static(b"b"))
    );
}

#[cfg(feature = "uuid")]
#[test]
fn uuids_hash_as_lowercase_hyphenated_text() {
    let id = uuid::Uuid::parse_str("67E55044-10B1-426F-9247-BB680E5FE0C8").expect("a uuid");
    let key = STACK.key(id);

    assert_eq!(key, STACK.key("67e55044-10b1-426f-9247-bb680e5fe0c8"));
    assert_eq!(key.hash(), 0xdbe9_9783_b26a_5b19);
}

#[test]
fn namespaces_are_validated() {
    let longest = "a".repeat(MAX_NAMESPACE_LEN);
    let longest: &'static str = longest.leak();
    let too_long: &'static str = format!("{longest}a").leak();

    for (name, expected) in [
        ("stack", Ok(())),
        ("_private", Ok(())),
        ("billing.invoice-v2", Ok(())),
        (longest, Ok(())),
        ("", Err(NamespaceError::Length)),
        (too_long, Err(NamespaceError::Length)),
        ("Stack", Err(NamespaceError::Character)),
        ("1stack", Err(NamespaceError::Character)),
        (".stack", Err(NamespaceError::Character)),
        ("st:ack", Err(NamespaceError::Character)),
        ("st\0ack", Err(NamespaceError::Character)),
        ("_rupa_migrations", Err(NamespaceError::Reserved)),
        ("_rupa", Ok(())),
    ] {
        assert_eq!(
            LockNamespace::try_new(name).map(|_| ()),
            expected,
            "{name:?}"
        );
    }
}

#[test]
fn mysql_names_fit_mysql() {
    let namespace: &'static str = "a".repeat(MAX_NAMESPACE_LEN).leak();
    let name = LockNamespace::new(namespace).key(u128::MAX).mysql_name();

    assert!(name.len() <= 64, "{name} has {} characters", name.len());
}

#[test]
fn answers_map_to_outcomes() {
    let key = STACK.key(1);

    assert_eq!(acquired(key, LockWait::Block, Some(true)), Ok(true));
    assert_eq!(acquired(key, LockWait::Try, Some(true)), Ok(true));
    assert_eq!(acquired(key, LockWait::Try, Some(false)), Ok(false));
    assert_eq!(
        acquired(key, LockWait::Block, Some(false)),
        Err(TxError::LockTimeout { key })
    );
    assert_eq!(
        acquired(key, LockWait::Try, None),
        Err(TxError::LockFailed { key })
    );
    assert_eq!(released(key, Some(true)), Ok(()));
    assert_eq!(
        released(key, Some(false)),
        Err(TxError::LockNotHeld { key })
    );
    assert_eq!(released(key, None), Err(TxError::LockNotHeld { key }));
}

#[test]
fn answers_read_booleans_integers_and_null() {
    let read = |value| answer(rows(value).expect("rows"));

    assert!(matches!(read(Value::Bool(true)), Ok(Some(true))));
    assert!(matches!(read(Value::I64(0)), Ok(Some(false))));
    assert!(matches!(read(Value::I64(1)), Ok(Some(true))));
    assert!(matches!(read(Value::Null(SqlType::I64)), Ok(None)));
    assert!(matches!(
        answer(Outcome::Affected(1)),
        Err(ResultError::ShapeMismatch)
    ));
}

#[test]
fn dialects_without_advisory_locks_are_refused() {
    assert_eq!(check(&crate::Postgres), Ok(()));
    assert_eq!(check(&crate::MySql), Ok(()));
    assert_eq!(check(&crate::Memory), Ok(()));
    assert_eq!(
        check(&crate::Sqlite),
        Err(TxError::Unsupported {
            dialect: DialectId::Sqlite,
            capability: Capability::AdvisoryLocks,
        })
    );
}

#[test]
fn deferred_releases_flush_in_order() {
    let state = LockState::new(DialectId::Postgres);
    let (a, b) = (STACK.key(1), STACK.key(2));

    state.defer(a);
    state.defer(b);

    assert!(state.is_pending());

    let mut sent = Vec::new();

    state
        .flush(|statement| {
            sent.push(statement.clone());
            Ok::<_, Fake>(())
        })
        .expect("flushed");

    assert_eq!(sent, [LockState::release(a), LockState::release(b)]);
    assert!(!state.is_pending());
    assert_eq!(state.usable(), Ok(()));
}

#[test]
fn a_release_that_lost_its_answer_poisons_the_connection() {
    let state = LockState::new(DialectId::Postgres);

    state.defer(STACK.key(1));

    let failed = state.flush(|_| Err(Fake::Lost));

    assert!(matches!(failed, Err(Fake::Lost)));
    assert!(
        state.is_poisoned(),
        "the release may or may not have happened"
    );
    assert!(state.is_pending(), "a poisoned connection needs cleaning");
    assert_eq!(state.usable(), Err(TxError::Poisoned));
    assert!(
        matches!(
            state.flush(|_| Ok::<_, Fake>(())),
            Err(Fake::Tx(TxError::Poisoned))
        ),
        "cleaning a poisoned connection fails, so pools discard it"
    );
}

#[test]
fn a_refused_release_stays_owed_first() {
    let state = LockState::new(DialectId::Postgres);
    let (a, b) = (STACK.key(1), STACK.key(2));

    state.defer(a);
    state.defer(b);

    let failed = state.flush(|_| Err(Fake::Refused));

    assert!(matches!(failed, Err(Fake::Refused)));
    assert!(
        !state.is_poisoned(),
        "the database answered: nothing was released"
    );
    assert!(state.is_pending(), "the connection still needs cleaning");
    assert_eq!(owed(&state), [a, b], "retried in the same order");
}

#[test]
fn a_release_failing_after_the_transaction_ended_is_not_reported() {
    for (error, poisoned) in [(Fake::Lost, true), (Fake::Refused, false)] {
        let state = LockState::new(DialectId::MySql);
        let key = STACK.key(1);

        state.after_control(&TxStatement::Begin(TxOptions::default()));
        state
            .before(&tx_acquire(key))
            .after(rows(Value::I64(1)))
            .expect("acquired");

        // The COMMIT succeeded; then the owed release fails.
        state.after_control(&TxStatement::Commit);
        state.flush_after_control(|_| Err(error.clone()));

        assert_eq!(state.is_poisoned(), poisoned, "{error:?}");
        assert!(
            state.is_pending(),
            "{error:?}: dirty, so the pool cleans or discards it"
        );
    }
}

#[test]
fn an_emulated_acquisition_poisons_only_when_its_answer_is_lost() {
    for (error, poisoned) in [(Fake::Lost, true), (Fake::Refused, false)] {
        let state = LockState::new(DialectId::MySql);

        state.after_control(&TxStatement::Begin(TxOptions::default()));

        let answered = state
            .before(&tx_acquire(STACK.key(1)))
            .after(Err(error.clone()));

        assert!(
            matches!(&answered, Err(e) if e.to_string() == error.to_string()),
            "{answered:?}"
        );
        assert_eq!(state.is_poisoned(), poisoned, "{error:?}");
    }
}

#[test]
fn an_owed_release_dropped_unsent_poisons_the_connection() {
    let state = LockState::new(DialectId::MySql);

    state.defer(STACK.key(1));
    drop(state.take().expect("owed"));

    assert!(state.is_poisoned());
}

#[test]
fn a_timed_out_wait_answers_false_only_for_timed_acquisitions() {
    let key = STACK.key(1);
    let timed = Statement::Lock(
        acquire_statement(
            key,
            LockScope::Session,
            LockWait::Timeout(std::time::Duration::from_secs(1)),
        )
        .expect("fits"),
    );

    let answer = answer(LockState::timed_out(&timed).expect("timed"));

    assert!(matches!(answer, Ok(Some(false))));
    assert_eq!(
        acquired(
            key,
            LockWait::Timeout(std::time::Duration::ZERO),
            Some(false)
        ),
        Err(TxError::LockTimeout { key })
    );
    assert!(LockState::timed_out(&tx_acquire(key)).is_none());
    assert!(LockState::timed_out(&LockState::release(key)).is_none());
}

#[test]
fn postgres_transaction_locks_are_not_tracked() {
    let state = LockState::new(DialectId::Postgres);
    let key = STACK.key(1);

    state.after_control(&TxStatement::Begin(TxOptions::default()));
    state
        .before(&tx_acquire(key))
        .after(rows(Value::Bool(true)))
        .expect("acquired");
    state.after_control(&TxStatement::Commit);

    assert!(!state.is_pending(), "the engine releases them itself");
}

#[test]
fn transaction_locks_behind_an_owed_rollback_owe_a_release() {
    for dialect in [DialectId::Postgres, DialectId::MySql] {
        let state = LockState::new(dialect);
        let key = STACK.key(1);

        state.after_control(&TxStatement::Begin(TxOptions::default()));

        assert!(
            !state.owes_release(true),
            "{dialect:?}: a rollback alone is no reason"
        );

        state
            .before(&tx_acquire(key))
            .after(rows(Value::Bool(true)))
            .expect("acquired");

        assert!(
            !state.owes_release(false),
            "{dialect:?}: the transaction is live"
        );
        assert!(
            state.owes_release(true),
            "{dialect:?}: held until the rollback is sent"
        );

        state.after_control(&TxStatement::Rollback);

        let released = if dialect == DialectId::Postgres {
            vec![]
        } else {
            vec![key]
        };

        assert_eq!(owed(&state), released, "{dialect:?}");
        assert!(!state.owes_release(true), "{dialect:?}: nothing is held");
    }
}

#[test]
fn postgres_transaction_locks_end_with_their_savepoint() {
    let state = LockState::new(DialectId::Postgres);
    let key = STACK.key(1);

    state.after_control(&TxStatement::Begin(TxOptions::default()));
    state.after_control(&TxStatement::Savepoint(1));
    state
        .before(&tx_acquire(key))
        .after(rows(Value::Bool(true)))
        .expect("acquired");
    state.after_control(&TxStatement::RollbackToSavepoint(1));

    assert!(!state.owes_release(true), "the server released it");
    assert!(!state.is_pending(), "and nothing is owed for it");
}

#[test]
fn emulated_locks_are_released_when_the_transaction_ends() {
    for end in [TxStatement::Commit, TxStatement::Rollback] {
        let state = LockState::new(DialectId::MySql);
        let key = STACK.key(1);

        state.after_control(&TxStatement::Begin(TxOptions::default()));
        state
            .before(&tx_acquire(key))
            .after(rows(Value::I64(1)))
            .expect("acquired");

        assert!(!state.is_pending(), "held until the transaction ends");

        state.after_control(&end);

        assert_eq!(owed(&state), [key], "{end:?}");
    }
}

#[test]
fn emulated_locks_follow_savepoints() {
    let state = LockState::new(DialectId::MySql);
    let (outer, inner, kept) = (STACK.key(0), STACK.key(1), STACK.key(2));
    let take = |key| {
        state
            .before(&tx_acquire(key))
            .after(rows(Value::I64(1)))
            .expect("acquired");
    };

    state.after_control(&TxStatement::Begin(TxOptions::default()));
    take(outer);
    state.after_control(&TxStatement::Savepoint(1));
    take(inner);
    state.after_control(&TxStatement::RollbackToSavepoint(1));

    assert_eq!(
        owed(&state),
        [inner],
        "a rolled-back savepoint releases its locks"
    );

    state.after_control(&TxStatement::Savepoint(1));
    take(kept);
    state.after_control(&TxStatement::ReleaseSavepoint(1));
    state.after_control(&TxStatement::Savepoint(1));
    state.after_control(&TxStatement::RollbackToSavepoint(1));

    assert!(
        !state.is_pending(),
        "a released savepoint's locks belong to the transaction"
    );

    state.after_control(&TxStatement::Commit);

    assert_eq!(owed(&state), [outer, kept]);
}

#[test]
fn emulated_locks_not_acquired_are_forgotten() {
    let state = LockState::new(DialectId::MySql);
    let key = STACK.key(1);

    state.after_control(&TxStatement::Begin(TxOptions::default()));

    for result in [
        rows(Value::I64(0)),
        rows(Value::Null(SqlType::I64)),
        Err(ResultError::NotFound.into()),
    ] {
        let answered = state.before(&tx_acquire(key)).after(result).map(answer);

        assert!(matches!(answered, Ok(Ok(Some(false) | None)) | Err(_)));
    }

    state.after_control(&TxStatement::Commit);

    assert!(!state.is_pending(), "nothing was acquired");
}

#[test]
fn an_emulated_lock_left_unanswered_poisons_the_connection() {
    let state = LockState::new(DialectId::MySql);
    let key = STACK.key(1);
    let statement = tx_acquire(key);

    state.after_control(&TxStatement::Begin(TxOptions::default()));
    drop(state.before(&statement));

    assert!(
        state.is_poisoned(),
        "a cancelled acquisition may or may not have taken the lock"
    );

    state.after_control(&TxStatement::Rollback);

    assert!(
        std::iter::from_fn(|| state.take().map(|owed| owed.key()))
            .next()
            .is_none(),
        "nothing is released on a guess"
    );
}

#[test]
fn unanswered_server_scoped_and_session_statements_do_not_poison() {
    let key = STACK.key(1);
    let session =
        Statement::Lock(acquire_statement(key, LockScope::Session, LockWait::Block).expect("fits"));
    let postgres = LockState::new(DialectId::Postgres);
    let mysql = LockState::new(DialectId::MySql);

    drop(postgres.before(&tx_acquire(key)));
    drop(mysql.before(&session));
    drop(mysql.before(&LockState::release(key)));

    assert!(!postgres.is_poisoned(), "the server owns transaction scope");
    assert!(
        !mysql.is_poisoned(),
        "session guards poison for themselves, in the lock API"
    );
}

#[test]
fn emulated_locks_outside_a_transaction_are_released_at_once() {
    let state = LockState::new(DialectId::MySql);
    let key = STACK.key(1);

    state
        .before(&tx_acquire(key))
        .after(rows(Value::I64(1)))
        .expect("acquired");

    assert_eq!(owed(&state), [key]);
}

#[test]
fn session_locks_are_not_tracked() {
    let state = LockState::new(DialectId::MySql);
    let key = STACK.key(1);
    let session =
        Statement::Lock(acquire_statement(key, LockScope::Session, LockWait::Try).expect("fits"));

    state.after_control(&TxStatement::Begin(TxOptions::default()));
    state
        .before(&session)
        .after(rows(Value::I64(1)))
        .expect("acquired");
    state.after_control(&TxStatement::Commit);

    assert!(!state.is_pending());
}

#[test]
fn timeouts_past_the_longest_wait_are_refused() {
    let key = STACK.key(1);
    let acquire = |timeout| acquire_statement(key, LockScope::Session, LockWait::Timeout(timeout));
    let over = MAX_LOCK_TIMEOUT + std::time::Duration::from_nanos(1);

    assert!(acquire(MAX_LOCK_TIMEOUT).is_ok(), "the limit itself fits");
    assert_eq!(
        acquire(over),
        Err(TxError::LockTimeoutTooLong { key, timeout: over }),
        "rounded up, it would be one millisecond too long"
    );
    assert_eq!(
        acquire(std::time::Duration::MAX).map(drop),
        Err(TxError::LockTimeoutTooLong {
            key,
            timeout: std::time::Duration::MAX
        })
    );
    assert!(
        acquire_statement(key, LockScope::Transaction, LockWait::Block).is_ok(),
        "only timed waits have a limit"
    );
}
