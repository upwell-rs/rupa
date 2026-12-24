//! A scalar type marked `#[column(json)]` is a document, not text.

use rupa::core::prepared::Placeholder;
use rupa::prelude::*;
use rupa::{bind, excluded};

/// A table with text beside text stored as documents.
#[derive(Entity)]
#[entity(table = "drafts", insert, update_columns)]
struct Draft {
    #[id] id: i64,
    name: String,
    #[column(json)] note: String,
    #[column(json)] old_note: Option<String>,
}

fn main() {
    let _ = update::<Draft>().set_expr(Draft::NOTE, bind("ok".to_owned()));
    let _ = update::<Draft>().set_expr(Draft::NOTE, Draft::OLD_NOTE.path("k").text());
    let _ = update::<Draft>().set_expr(Draft::OLD_NOTE, Placeholder::<String>::new(0));
    let _ = Draft::NOTE.to(excluded(Draft::NAME));
    let _ = Draft::NAME.to(excluded(Draft::NOTE));
}
