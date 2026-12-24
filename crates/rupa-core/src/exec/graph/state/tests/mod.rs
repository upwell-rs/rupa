//! Tests that run a graph by hand: the statements it asks for on each
//! dialect, and the outcomes it refuses.

pub(in crate::exec::graph) mod fixtures;
mod inserts;
mod runs;
mod updates;

use super::*;
use crate::column::{ColumnMeta, Generated, StorageKind};
use crate::error::ErrorKind;
use crate::ir::{BinOp, ColumnRef, ExprNode, FromClause, Insert, Select, TableRef, Update};
use crate::key::KeyError;
use crate::model::NestedInsert;
use crate::row::ValueRows;
use crate::value::SqlType;

use fixtures::*;
