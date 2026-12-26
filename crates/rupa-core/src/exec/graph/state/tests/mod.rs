//! Tests that run a graph by hand: the statements it asks for on each
//! dialect, and the outcomes it refuses.

mod children;
mod deletes;
pub(in crate::exec::graph) mod fixtures;
mod identities;
mod inserts;
mod joined;
mod joined_new;
mod nested;
mod returns;
mod runs;
mod updates;

use super::*;
use crate::column::{ColumnMeta, Generated, StorageKind};
use crate::error::ErrorKind;
use crate::ir::{BinOp, ColumnRef, ExprNode, FromClause, Insert, Select, TableRef, UnOp, Update};
use crate::key::{KeyError, KeyWriter};
use crate::model::{KeyedModel, NestedInsert, NestedUpdate};
use crate::row::ValueRows;
use crate::value::SqlType;

use fixtures::{
    Events, Line, Lines, Order, Orders, RETURNING, Tokens, both, column, equal, insert, key,
    last_id, lines, order, read, refused, row, rows, run, text, update, update_order,
    update_order_to, value, wrote,
};
