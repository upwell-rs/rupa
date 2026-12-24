//! Tests that execute a write on fake connections, in both modes: what is
//! sent, and what is left behind when a write fails or is cancelled.

mod cancels;
mod fake;
mod runs;

use std::task::{Context, Poll, Waker};

use super::keys::StoredKey;
use super::state::tests::fixtures::{Line, row};
use super::{Graph, Write};
use crate::asynchronous::{self, BoxExecutor, TxConnection as _};
use crate::dialect::{DialectId, DynDialect};
use crate::entity::Relation;
use crate::error::{ResultError, TxError, WriteError};
use crate::exec::tests::Fake;
use crate::exec::{Awaited, Engine, Execute, Immediate, Outcome, now};
use crate::ir::{Statement, TxStatement};
use crate::lock::{LockKey, LockState};
use crate::query::Expect;
use crate::sync;
use crate::tx::{PendingRollback, TxOptions, TxSlot};
use crate::value::Value;

pub(crate) use super::state::tests::fixtures::{Order, Orders, order};
pub(crate) use fake::Conn;
use fake::{Held, Odd};

/// Inserts an order with `lines` lines, and gives back its id.
fn insert_order(lines: i32) -> Write<i64> {
    let lines = (0..lines).map(|number| Line { number, sku: "pen" });
    let order: Order = order(None, lines.collect());

    Write::new(Graph::inserting::<Orders, _>(&order), i64::from_key)
}

/// Updates the order `id`, and gives back nothing.
fn update_order(id: Option<i64>) -> Write<()> {
    let order = order(id, Vec::new());

    Write::new(Graph::updating::<Orders, _>(&order), |_| Ok(()))
}
