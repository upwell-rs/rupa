//! Advisory-lock statements: one row with one nullable boolean, the key's
//! hash always bound.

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
        let function = match lock.action {
            LockAction::Acquire {
                scope: LockScope::Transaction,
                wait: LockWait::Block,
            } => "SELECT true FROM pg_advisory_xact_lock(",
            LockAction::Acquire {
                scope: LockScope::Transaction,
                wait: LockWait::Try,
            } => "SELECT pg_try_advisory_xact_lock(",
            LockAction::Acquire {
                scope: LockScope::Session,
                wait: LockWait::Block,
            } => "SELECT true FROM pg_advisory_lock(",
            LockAction::Acquire {
                scope: LockScope::Session,
                wait: LockWait::Try,
            } => "SELECT pg_try_advisory_lock(",
            LockAction::Release => "SELECT pg_advisory_unlock(",
        };
        let (high, low) = lock.key.pg_keys();

        self.sql.push_str(function);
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
