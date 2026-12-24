//! The plan of a `schema_change!` as a value, which the crate's own build
//! script can't get by running the migration. The steps are the ones the
//! macro lowers, read by the same parser, and make the same plan.

mod columns;
mod lower;
mod marks;
mod names;

pub(crate) use lower::{Lowered, lower};
pub(crate) use names::Unknown;
