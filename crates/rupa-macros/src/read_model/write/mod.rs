//! `#[derive(Model)]` output for `insert` and `update`: the model as a write
//! shape of its base, and the checks of what the options need.
//!
//! A shape is only emitted for a model it writes whole. One inserted under a
//! parent (`insert(parent = ..)`) is no `Insertable`: a value inserted on its
//! own would lack the parent's columns. A model with nested written fields
//! gets neither shape, since a statement writing one would drop its rows: it
//! gets an `InsertValue` and an `UpdateValue` impl of its own instead. The
//! traits of the write graph are emitted for every model with a write option,
//! and `KeyedModel` for every model with a key.

mod bounds;
mod checks;
mod children;
mod field;
mod flat;
mod graph;
mod joined;
mod joined_checks;
mod model;
