//! The execution engine shared by both modes, compiled only with one of them.

mod mode;
mod preflight;
mod query;
mod run_error;
mod script;

pub(crate) use mode::mode;
pub(crate) use preflight::{adopted, schedule, undo};
pub(crate) use query::query;
pub(crate) use run_error::finish;
pub(crate) use script::{prepare_schema, prepare_script};
