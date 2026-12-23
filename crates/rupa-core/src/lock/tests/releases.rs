//! The releases a connection owes, and when it is poisoned.

use super::*;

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
