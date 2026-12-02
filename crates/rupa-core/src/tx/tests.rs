use super::*;

#[test]
fn pending_rollbacks_merge_into_the_outermost() {
    let p = PendingRollback::default();
    assert_eq!(p.statement(), None);
    p.defer(2);
    p.defer(1);
    p.defer(3);
    assert_eq!(p.statement(), Some(TxStatement::RollbackToSavepoint(1)));
    p.defer(0);
    assert_eq!(p.statement(), Some(TxStatement::Rollback));
    p.clear(TxStatement::Rollback);
    assert!(!p.is_pending());
}

#[test]
fn clearing_a_sent_rollback_keeps_one_deferred_meanwhile() {
    let p = PendingRollback::default();

    p.defer(2);
    let sent = p.statement().expect("a rollback to the savepoint is owed");
    p.defer(0);
    p.clear(sent);

    assert_eq!(p.statement(), Some(TxStatement::Rollback));

    p.clear(TxStatement::Rollback);

    assert!(!p.is_pending());
}

#[test]
fn a_slot_opens_one_transaction_per_level() {
    let slot = TxSlot::default();
    let top = slot.claim(0).expect("a free slot");

    assert!(slot.is_open());
    assert!(matches!(slot.claim(0), Err(TxError::AlreadyOpen)));
    assert!(
        matches!(slot.claim(2), Err(TxError::AlreadyOpen)),
        "a savepoint opens only at the innermost depth"
    );

    let child = slot.claim(1).expect("a savepoint in the transaction");

    assert!(
        matches!(slot.claim(1), Err(TxError::AlreadyOpen)),
        "a sibling savepoint would share the first's name"
    );

    drop(child);
    slot.claim(1).expect("a freed level").keep();
    slot.release(1);
    drop(top);

    assert!(!slot.is_open(), "an unkept claim frees its level");

    slot.claim(0).expect("a freed slot").keep();

    assert!(slot.is_open(), "a kept claim holds its level");

    slot.release(0);

    assert!(!slot.is_open());
}

#[test]
fn nested_transactions_refuse_options() {
    assert_eq!(
        open_statement::<TxError>(1, TxOptions::default().read_only()),
        Err(TxError::OptionsOnNested)
    );
    assert_eq!(
        open_statement::<TxError>(1, TxOptions::default().write()),
        Err(TxError::OptionsOnNested)
    );
    assert_eq!(
        open_statement::<TxError>(2, TxOptions::default()),
        Ok(TxStatement::Savepoint(2))
    );
}

#[test]
fn access_builders_replace_each_other() {
    assert_eq!(TxOptions::default().access, TxAccess::ReadWrite);
    assert_eq!(TxOptions::default().write().access, TxAccess::Write);
    assert_eq!(
        TxOptions::default().write().read_only().access,
        TxAccess::ReadOnly
    );
    assert_eq!(
        TxOptions::default().read_only().write().access,
        TxAccess::Write
    );
    assert!(!TxOptions::default().write().is_default());
}

#[test]
fn a_read_slot_is_busy_until_its_reading_drops() {
    let slot = ReadSlot::new();

    assert_eq!(slot.check(), Ok(()));

    let reading = slot.enter().expect("no result is open yet");

    assert_eq!(slot.check(), Err(crate::error::TxError::Busy));
    assert!(
        matches!(slot.enter(), Err(crate::error::TxError::Busy)),
        "a second result cannot open"
    );
    assert!(slot.is_reading());

    drop(reading);

    assert_eq!(slot.check(), Ok(()));
    assert!(!slot.is_reading());
}
