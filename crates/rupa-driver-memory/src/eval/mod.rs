//! Expression evaluation with SQL semantics: three-valued logic (`NULL` is
//! "unknown"), Postgres' NULL ordering, and Postgres-compatible LIKE and casts.

mod cast;
mod compare;
mod node;
mod scope;
#[cfg(test)]
mod tests;

pub(crate) use compare::{compare, sort_cmp};
pub(crate) use node::{eval, keeps};
pub(crate) use scope::Scope;
