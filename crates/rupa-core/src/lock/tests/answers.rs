//! What the answers of lock statements mean.

use super::*;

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
