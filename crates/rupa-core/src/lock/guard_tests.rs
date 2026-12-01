//! Session guards on a fake connection that answers every acquisition the
//! same way and counts the releases it is sent.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::dialect::{DialectId, Postgres};
use crate::exec::{ExecError, Immediate};
use crate::ir::{LockAction, Statement, TxStatement};
use crate::query::Expect;
use crate::row::ValueRows;
use crate::sync::{Executor, TxConnection};
use crate::tx::TxSlot;

const STACK: LockNamespace = LockNamespace::new("stack");

/// The fake's error: only the typed errors the guards raise themselves.
#[derive(Debug, thiserror::Error)]
enum Fake {
    #[error(transparent)]
    Tx(#[from] TxError),
    #[error(transparent)]
    Result(#[from] ResultError),
}

impl ExecError for Fake {
    fn result_error(&self) -> Option<&ResultError> {
        match self {
            Fake::Result(e) => Some(e),
            Fake::Tx(_) => None,
        }
    }
}

/// A connection on which every acquisition answers `free`: `false` is
/// another session holding the key.
#[derive(Debug)]
struct FakeConn {
    free: bool,
    releases: AtomicUsize,
    locks: LockState,
    slot: TxSlot,
}

impl FakeConn {
    fn new(free: bool) -> Self {
        Self {
            free,
            releases: AtomicUsize::new(0),
            locks: LockState::new(DialectId::Postgres),
            slot: TxSlot::default(),
        }
    }

    fn answer(&self, statement: &Statement) -> Result<Outcome, Fake> {
        let answer = match statement {
            Statement::Lock(LockStatement {
                action: LockAction::Release,
                ..
            }) => {
                self.releases.fetch_add(1, Ordering::Relaxed);

                true
            }
            _ => self.free,
        };

        Ok(Outcome::Rows(Box::new(ValueRows::new(vec![vec![
            Value::Bool(answer),
        ]]))))
    }

    fn releases(&self) -> usize {
        self.releases.load(Ordering::Relaxed)
    }
}

impl crate::exec::Engine for FakeConn {
    type Completion = Immediate;
}

impl Executor for FakeConn {
    type Dialect = Postgres;
    type Error = Fake;

    fn dialect(&self) -> &Postgres {
        &Postgres
    }

    fn execute(&self, statement: &Statement, _expect: Expect) -> Result<Outcome, Fake> {
        self.answer(statement)
    }
}

impl TxConnection for FakeConn {
    fn control(&self, _statement: TxStatement) -> Result<(), Fake> {
        Ok(())
    }

    fn defer_rollback(&self, _depth: u32) {}

    fn defer_unlock(&self, key: LockKey) {
        self.locks.defer(key);
    }

    fn poison(&self) {
        self.locks.poison();
    }

    fn is_dirty(&self) -> bool {
        self.locks.is_pending()
    }

    fn clean(&self) -> Result<(), Fake> {
        Ok(())
    }

    fn slot(&self) -> &TxSlot {
        &self.slot
    }
}

#[test]
fn a_contended_sync_try_releases_nothing() {
    use super::sync::SessionLocking as _;

    let key = LockKey::new(STACK, 1);
    let conn = FakeConn::new(false);

    assert!(conn.try_lock_session(key).expect("asked").is_none());
    assert_eq!(conn.releases(), 0, "the lock was never taken");
    assert!(!conn.is_dirty());
}

#[test]
fn a_taken_sync_try_releases_once_on_drop() {
    use super::sync::SessionLocking as _;

    let key = LockKey::new(STACK, 1);
    let conn = FakeConn::new(true);

    drop(conn.try_lock_session(key).expect("asked").expect("taken"));

    assert_eq!(conn.releases(), 1);
}

#[cfg(feature = "async")]
mod asynchronous {
    use std::future::Future;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    use super::*;
    use crate::asynchronous::{Executor, TxConnection};
    use crate::exec::Awaited;

    /// [`FakeConn`] as an async connection, which defers the releases of
    /// dropped guards as async drivers do.
    #[derive(Debug)]
    struct AsyncFake(FakeConn);

    impl crate::exec::Engine for AsyncFake {
        type Completion = Awaited;
    }

    impl Executor for AsyncFake {
        type Dialect = Postgres;
        type Error = Fake;

        fn dialect(&self) -> &Postgres {
            &Postgres
        }

        fn execute(
            &self,
            statement: &Statement,
            _expect: Expect,
        ) -> impl Future<Output = Result<Outcome, Fake>> + Send {
            std::future::ready(self.0.answer(statement))
        }
    }

    impl TxConnection for AsyncFake {
        fn control(
            &self,
            _statement: TxStatement,
        ) -> impl Future<Output = Result<(), Fake>> + Send {
            std::future::ready(Ok(()))
        }

        fn defer_rollback(&self, _depth: u32) {}

        fn defer_unlock(&self, key: LockKey) {
            self.0.locks.defer(key);
        }

        fn poison(&self) {
            self.0.locks.poison();
        }

        fn is_dirty(&self) -> bool {
            self.0.locks.is_pending()
        }

        fn clean(&self) -> impl Future<Output = Result<(), Fake>> + Send {
            std::future::ready(Ok(()))
        }

        fn slot(&self) -> &TxSlot {
            &self.0.slot
        }
    }

    /// Polls `future`, which the fake answers at once, to its output.
    fn now<F: Future>(future: F) -> F::Output {
        let mut cx = Context::from_waker(Waker::noop());

        match pin!(future).poll(&mut cx) {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("the fake answers at once"),
        }
    }

    #[test]
    fn a_contended_async_try_owes_nothing() {
        use crate::lock::asynchronous::SessionLocking as _;

        let key = LockKey::new(STACK, 1);
        let conn = AsyncFake(FakeConn::new(false));

        assert!(now(conn.try_lock_session(key)).expect("asked").is_none());
        assert!(!conn.owes_lock_release(), "the pool keeps the connection");
        assert!(!conn.is_dirty());
    }

    #[test]
    fn a_taken_async_try_owes_its_release_on_drop() {
        use crate::lock::asynchronous::SessionLocking as _;

        let key = LockKey::new(STACK, 1);
        let conn = AsyncFake(FakeConn::new(true));

        drop(
            now(conn.try_lock_session(key))
                .expect("asked")
                .expect("taken"),
        );

        assert!(conn.owes_lock_release());
    }
}
