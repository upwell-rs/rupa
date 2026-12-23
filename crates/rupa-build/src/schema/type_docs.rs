//! The rustdoc of generated enums and composites: the comments,
//! the type or columns they are for, and the columns that use them.
//!
//! As in [`docs`](super::docs), comments are escaped and names are code
//! spans, so no SQL or database text can become Markdown.

use super::docs::{code, start};
use super::model::{CompositeItem, EnumItem, Storage};
use super::resolve::type_key;

/// The doc lines of an enum, one of `enums`.
pub(super) fn enumeration(item: &EnumItem<'_>, enums: &[EnumItem<'_>]) -> Vec<String> {
    let ty = item.ty;
    let mut lines = start(
        &item.docs,
        ty.and_then(|ty| ty.docs.as_deref()),
        ty.and_then(|ty| ty.comment.as_deref()),
    );
    let columns: Vec<String> = item.columns.iter().map(|column| code(column)).collect();

    lines.push(match item.ty {
        Some(ty) => format!("The PostgreSQL enum {}.", code(&type_key(ty))),
        None => match item.declared {
            Some(name) => format!("The enum {} of the migrations.", code(name)),
            None if columns.len() == 1 => {
                format!("The labels of the column {}.", columns[0])
            }
            None => format!("The labels of the columns {}.", columns.join(", ")),
        },
    });
    lines.extend(users(&item.users));

    if !item.alike.is_empty() {
        let alike: Vec<String> = item.alike.iter().map(|&at| code(&enums[at].name)).collect();

        lines.push(String::new());
        lines.push(format!(
            "Other enums with the same labels, which could share one: {}.",
            alike.join(", ")
        ));
    }

    if item.storage == Storage::Bits {
        lines.push(String::new());
        lines.push(
            "A `SET` column holds a set of it, an `enumset::EnumSet`: the application depends \
             on `enumset` itself, since its derive doesn't work through a re-export. Each \
             variant keeps the discriminant of its bit."
                .to_owned(),
        );
    }

    lines
}

/// The doc lines of the variant of `label`, after the lines `own` of the
/// migrations.
pub(super) fn variant(own: &[&str], label: &str) -> Vec<String> {
    let mut lines = start(own, None, None);

    lines.push(format!("The label {}.", code(label)));

    lines
}

/// The doc lines of a composite.
pub(super) fn composite(item: &CompositeItem<'_>) -> Vec<String> {
    let ty = item.ty;
    let mut lines = start(&item.docs, ty.docs.as_deref(), ty.comment.as_deref());

    lines.push(format!(
        "The PostgreSQL composite type {}. Every field is an `Option`, since PostgreSQL can't \
         make one `NOT NULL`.",
        code(&type_key(ty))
    ));
    lines.extend(users(&item.users));

    lines
}

/// The lines listing `users`, the columns and attributes of a type.
fn users(users: &[String]) -> Vec<String> {
    let mut lines = vec![String::new()];

    match users.is_empty() {
        true => lines.push("No column uses it.".to_owned()),
        false => {
            lines.push("Used by:".to_owned());
            lines.extend(users.iter().map(|user| format!("- {}", code(user))));
        }
    }

    lines
}
