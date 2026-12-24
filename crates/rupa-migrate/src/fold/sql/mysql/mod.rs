//! Reading MySQL's statements, as a migration's session runs them: a backslash
//! is an ordinary character, and `"` quotes a string.

mod alter;
mod columns;
mod data_types;
mod expression;
mod keys;
mod options;
mod programs;
mod read;
mod tables;
mod tokens;

pub(super) use expression::columns;
pub(super) use read::read;
pub(super) use tokens::Tokens;
