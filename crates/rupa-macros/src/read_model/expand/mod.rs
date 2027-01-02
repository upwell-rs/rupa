//! `#[derive(Model)]` output: the handle struct, `Part`, `FromRow` and
//! `Model`.
//!
//! Sources are numbered from the model's base, `0`: the global joins are
//! `1..=g`, then each joined field takes its part's sources, in field
//! order. Every number is relative to the `base` the generated functions
//! receive, so the same code serves a model read on its own and one nested
//! in another.

mod bounds;
mod emitted;
mod fields;
mod joins;
mod loaded;
mod model;
mod presence;

use self::emitted::{Emitted, Locals};
