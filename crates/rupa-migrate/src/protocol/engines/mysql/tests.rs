use std::time::Duration;

use rupa_core::Value;

use super::State;
use crate::protocol::Timeouts;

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
fn session_limits_bind_whole_lock_wait_seconds_and_keep_unset_ones() {
    let own = [Value::I64(31_536_000), Value::I64(50), Value::I64(0)];
    let bounded = |lock_wait, statement| {
        State {
            timeouts: Timeouts {
                statement,
                lock_wait,
            },
            ..State::default()
        }
        .bounded(&own)
    };

    assert_eq!(
        bounded(Some(Duration::from_millis(1500)), None),
        [Value::I64(2), Value::I64(2), Value::I64(0)]
    );
    assert_eq!(
        bounded(Some(Duration::ZERO), Some(Duration::ZERO)),
        [Value::I64(1), Value::I64(1), Value::I64(1)]
    );
    assert_eq!(
        bounded(None, Some(Duration::from_millis(250))),
        [Value::I64(31_536_000), Value::I64(50), Value::I64(250)]
    );
    assert_eq!(
        bounded(Some(Duration::MAX), Some(Duration::MAX)),
        [
            Value::I64(31_536_000),
            Value::I64(31_536_000),
            Value::I64(i64::from(u32::MAX))
        ]
    );
}
