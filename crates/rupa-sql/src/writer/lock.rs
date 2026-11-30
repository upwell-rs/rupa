//! Advisory-lock statements: one row with one nullable boolean, the key's
//! hash always bound.

use std::time::Duration;

use rupa_core::ir::{LockAction, LockScope, LockStatement, LockWait};
use rupa_core::{Capability, DialectId, Value};

use super::Writer;
use crate::RenderError;

/// MySQL's `GET_LOCK` timeout that waits without limit.
const MYSQL_WAIT_FOREVER: i64 = -1;

impl Writer<'_> {
    pub(super) fn lock(&mut self, lock: &LockStatement) -> Result<(), RenderError> {
        match self.dialect.id() {
            DialectId::Postgres => self.postgres_lock(lock),
            DialectId::MySql => self.mysql_lock(lock),
            _ => {
                return Err(RenderError::UnsupportedCapability(
                    Capability::AdvisoryLocks,
                ));
            }
        }

        Ok(())
    }

    /// The two-key (`int4`, `int4`) functions. The waiting ones return
    /// `void`, so they are called in `FROM` for a row of their own.
    fn postgres_lock(&mut self, lock: &LockStatement) {
        let (scope, wait) = match lock.action {
            LockAction::Acquire { scope, wait } => (scope, wait),
            LockAction::Release => {
                self.sql.push_str("SELECT pg_advisory_unlock(");
                self.postgres_key(lock);

                return;
            }
        };
        let waiting = match scope {
            LockScope::Transaction => "pg_advisory_xact_lock(",
            LockScope::Session => "pg_advisory_lock(",
        };

        match wait {
            LockWait::Block => {
                self.sql.push_str("SELECT true FROM ");
                self.sql.push_str(waiting);
                self.postgres_key(lock);
            }
            LockWait::Try | LockWait::Timeout(Duration::ZERO) => {
                self.sql.push_str(match scope {
                    LockScope::Transaction => "SELECT pg_try_advisory_xact_lock(",
                    LockScope::Session => "SELECT pg_try_advisory_lock(",
                });
                self.postgres_key(lock);
            }
            LockWait::Timeout(timeout) => self.postgres_timed(lock, waiting, timeout),
        }
    }

    /// Waits under a `lock_timeout` of its own, in one statement: `p` reads
    /// the current setting, `t` sets the timeout transaction-locally, the
    /// lateral `l` takes the lock only after `t` (it filters on its
    /// result), and the select list restores the old setting once `l` has
    /// a row. The `OFFSET 0` fences keep the planner from merging the
    /// steps. Timing out raises SQLSTATE `55P03`, which the driver maps to
    /// a `false` answer; the error undoes the setting with its (sub)
    /// transaction.
    fn postgres_timed(&mut self, lock: &LockStatement, waiting: &str, timeout: Duration) {
        // At least 1ms: a `lock_timeout` of 0 waits forever.
        let millis = i64::try_from(timeout.as_nanos().div_ceil(1_000_000))
            .unwrap_or(i64::MAX)
            .max(1);

        self.sql.push_str(
            "SELECT set_config('lock_timeout', t.previous, true) IS NOT NULL \
             FROM (SELECT p.previous, set_config('lock_timeout', CAST(CAST(",
        );
        self.owned_param(Value::I64(millis));
        self.sql.push_str(
            " AS int8) AS text), true) AS applied \
             FROM (SELECT current_setting('lock_timeout') AS previous OFFSET 0) AS p \
             OFFSET 0) AS t, LATERAL (SELECT ",
        );
        self.sql.push_str(waiting);
        self.postgres_key(lock);
        self.sql
            .push_str(" WHERE t.applied IS NOT NULL OFFSET 0) AS l");
    }

    /// `$high, $low)`.
    fn postgres_key(&mut self, lock: &LockStatement) {
        let (high, low) = lock.key.pg_keys();

        self.owned_param(Value::I32(high));
        self.sql.push_str(", ");
        self.owned_param(Value::I32(low));
        self.sql.push(')');
    }

    /// Named locks belong to the session whatever the scope; the driver's
    /// `LockState` releases transaction-scoped ones.
    fn mysql_lock(&mut self, lock: &LockStatement) {
        let name = Value::Text(lock.key.mysql_name());

        match lock.action {
            LockAction::Acquire { wait, .. } => {
                let timeout = match wait {
                    LockWait::Block => MYSQL_WAIT_FOREVER,
                    LockWait::Try => 0,
                    // Whole seconds, rounded up so it never waits less.
                    LockWait::Timeout(timeout) => {
                        let up = u64::from(timeout.subsec_nanos() > 0);

                        i64::try_from(timeout.as_secs().saturating_add(up)).unwrap_or(i64::MAX)
                    }
                };

                self.sql.push_str("SELECT GET_LOCK(");
                self.owned_param(name);
                self.sql.push_str(", ");
                self.owned_param(Value::I64(timeout));
                self.sql.push(')');
            }
            LockAction::Release => {
                self.sql.push_str("SELECT RELEASE_LOCK(");
                self.owned_param(name);
                self.sql.push(')');
            }
        }
    }
}
