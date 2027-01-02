//! Tests that execute a write on fake connections, in both modes: what is
//! sent, and what is left behind when a write fails or is cancelled.

mod cancels;
mod fake;
mod returning;
mod runs;
mod writes;

use std::task::{Context, Poll, Waker};

use super::state::tests::fixtures::{row, rows};
use super::{Graph, Write};
use crate::asynchronous::{self, BoxExecutor, TxConnection as _};
use crate::dialect::{DialectId, DynDialect};
use crate::entity::{IdValues, Relation};
use crate::error::{ResultError, TxError, WriteError};
use crate::exec::tests::Fake;
use crate::exec::{Awaited, Engine, ExecError as _, Execute, Immediate, Outcome, now};
use crate::ir::{Statement, TxStatement};
use crate::lock::{LockKey, LockState};
use crate::query::Expect;
use crate::sync;
use crate::tx::{PendingRollback, TxOptions, TxSlot};
use crate::value::{SqlType, Value};

pub(crate) use super::state::tests::fixtures::{Events, Order, Orders, Tokens, lines, order};
use fake::Odd;
pub(crate) use fake::{Conn, Held};
