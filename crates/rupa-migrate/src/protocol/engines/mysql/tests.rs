use std::time::Duration;

use rupa_core::Value;

use super::State;

#[test]
fn lock_waits_round_up_to_whole_seconds_and_saturate() {
    let wait = |lock_timeout| State {
        lock_timeout,
        ..State::default()
    };

    assert_eq!(wait(Duration::ZERO).lock_seconds(), 0);
    assert_eq!(wait(Duration::from_millis(250)).lock_seconds(), 1);
    assert_eq!(wait(Duration::from_secs(2)).lock_seconds(), 2);
    assert_eq!(wait(Duration::MAX).lock_seconds(), i64::MAX);
}

#[test]
fn lock_waits_bind_whole_seconds_for_both_settings() {
    let bounded = |lock_wait_timeout| {
        State {
            lock_wait_timeout,
            ..State::default()
        }
        .bounded()
    };

    assert_eq!(bounded(None), None);
    assert_eq!(
        bounded(Some(Duration::from_millis(1500))),
        Some([Value::I64(2), Value::I64(2)])
    );
    assert_eq!(
        bounded(Some(Duration::ZERO)),
        Some([Value::I64(1), Value::I64(1)])
    );
    assert_eq!(
        bounded(Some(Duration::MAX)),
        Some([Value::I64(31_536_000), Value::I64(31_536_000)])
    );
}
