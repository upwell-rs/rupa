//! `update, returning` needs a repository method.
use rupa::prelude::*;
/// A note.
#[derive(Debug, Entity)]
#[entity(table = "notes", insert, update)]
pub struct Note { #[id(generated)] id: i64, title: String }

#[query(update, returning)]
fn edit(note: &Note) -> Note;
fn main() {}
