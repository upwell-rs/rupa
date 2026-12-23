//! `schema_change!`: a migration written as steps, which
//! [`rupa_schema_syntax`] reads here and in `rupa-build`.
//!
//! Each step is one call of a `Plan` builder. The types of columns are the
//! author's own tokens, and each is checked at compile time to be the column
//! type its name stands for, since the build script knows only the name.

mod attributes;
mod checks;
mod columns;
mod created;
mod expand;
mod names;
mod steps;

pub use expand::expand;
