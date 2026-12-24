//! `insert` on a model that holds nothing an insert writes.
use rupa::prelude::*;

/// A note whose text may be missing, so an insert needs no column.
#[derive(Entity)]
#[entity(table = "notes", insert)]
pub struct Note { #[id(generated)] pub id: i64, pub text: Option<String>, #[column(generated)] pub added: i64 }

/// The database generates both columns.
#[derive(Model)]
#[model(entity = Note, insert)]
pub struct Stamp { #[id] id: Option<i64>, added: i64 }

/// The same for a generic model, whether or not it is used.
#[derive(Model)]
#[model(entity = Note, insert)]
pub struct AnyStamp<A> { added: A }

/// One column is enough.
#[derive(Model)]
#[model(entity = Note, insert)]
pub struct Text { #[id] id: Option<i64>, text: Option<String> }

fn main() {}
