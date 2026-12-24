//! Reading PostgreSQL's statements.
//!
//! `sqlparser` splits a statement into tokens; its parser refuses many of the
//! clauses migrations use, so the clauses are read here.

mod alter;
mod built_in;
mod columns;
mod comment;
mod data_types;
mod index_labels;
mod indexes;
mod keys;
mod names;
mod programs;
mod queries;
mod read;
mod tables;
mod types;

pub(super) use queries::is_known_call;
pub(super) use read::read;
