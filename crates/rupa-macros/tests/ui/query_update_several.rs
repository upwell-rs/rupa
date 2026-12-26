//! A `#[query]` function builds one query, and several updates are one each.
use rupa::prelude::*;

/// A note.
#[derive(Entity)]
#[entity(table = "notes", update)]
pub struct Note { #[id] id: i64, title: String }

#[query(update)]
pub fn save_all(notes: &[Note]) -> u64;

fn main() {}
