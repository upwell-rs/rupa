//! The enums of a schema: one per PostgreSQL enum type, one per enum the
//! migrations declare, and one per other MySQL `ENUM` or `SET` column unless
//! options share one between columns.

mod bits;
mod candidates;
mod item;
mod resolve;

pub(in crate::schema) use resolve::resolve;
