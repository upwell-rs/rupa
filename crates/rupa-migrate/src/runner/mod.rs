//! The execution engine shared by both modes, compiled only with one of them.

mod context;
mod entries;
mod failure;
mod mode;
mod observed;
mod preflight;
mod query;
mod run_error;
mod script;

pub(crate) use context::context;
pub(crate) use entries::entries;
pub(crate) use mode::mode;
pub(crate) use observed::{migration, observed, observed_run, run, schema_change, script};
pub(crate) use preflight::{adopted, schedule, undo};
pub(crate) use query::query;
pub(crate) use run_error::finish;
pub(crate) use script::prepare_script;

pub(crate) use crate::status::Recorded;
