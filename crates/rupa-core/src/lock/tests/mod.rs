//! Tests of advisory locks: their keys, the answers of their statements
//! and the releases a connection owes.

mod answers;
mod keys;
mod releases;
mod tracking;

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
