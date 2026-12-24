//! Tests of advisory locks: their keys, the answers of their statements
//! and the releases a connection owes.

mod answers;
mod keys;
mod releases;
mod support;
mod tracking;

use super::*;
use crate::dialect::DialectId;
use crate::ir::{Statement, TxOptions, TxStatement};
use crate::row::ValueRows;
use support::{Fake, STACK, owed, rows, tx_acquire};
