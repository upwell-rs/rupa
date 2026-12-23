//! Reading PostgreSQL's statements.
//!
//! `sqlparser` splits a statement into tokens; its parser refuses many of the
//! clauses migrations use, so the clauses are read here.

mod alter;
mod built_in;
mod clauses;
mod columns;
mod comment;
mod data_types;
mod index_labels;
mod indexes;
mod keys;
mod links;
mod names;
mod programs;
mod queries;
mod read;
mod references;
mod routines;
mod tables;
mod triggers;
mod types;
mod words;

pub(super) use queries::{OWN, is_bare_call, is_known_call};
pub(super) use read::read;
