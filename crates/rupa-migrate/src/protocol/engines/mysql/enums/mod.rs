//! Changing the labels of an enum's columns. MySQL's `ENUM` and `SET` list
//! them in the column, and only `MODIFY COLUMN` with the whole definition
//! changes them, so each column is restated from the definition the server
//! reports, with nothing but its labels, and a default that is a renamed
//! label, replaced.

mod definition;
mod statements;
mod steps;

pub use statements::*;

pub(super) use steps::enum_steps;

#[cfg(test)]
mod tests;
