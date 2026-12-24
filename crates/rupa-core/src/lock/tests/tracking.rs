//! Which locks a transaction tracks and releases.

use super::*;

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
