//! A table without a key has no row an update can name.
use rupa::prelude::*;

rupa::table!(
    /// Events, which have no key.
    Events = "events" { id: i64, note: String }
);

/// `id` is not a key, so it cannot be marked `#[id]`.
#[derive(Model)]
#[model(entity = Events, update)]
pub struct Edit { #[id] id: i64, note: String }

fn main() {}
