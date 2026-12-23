//! What a `schema_change!` says of the generated code, as the constant the
//! macro makes of it.

use rupa_migrate::{AttributeTarget, EntityAttributes};
use rupa_schema_syntax::Target;

use super::names::{Unknown, list, table, text, ty};
use crate::schema::UnknownPart;

pub(super) fn lower(
    given: &rupa_schema_syntax::EntityAttributes,
) -> Result<EntityAttributes, Unknown> {
    let target = match &given.target {
        Target::Table(name) => AttributeTarget::Table(table(name)),
        Target::Column {
            table: name,
            column,
            ..
        } => AttributeTarget::Column {
            table: table(name),
            column: text(column),
        },
        Target::Type(name) => AttributeTarget::Type(ty(name)),
        Target::Member {
            ty: name, member, ..
        } => AttributeTarget::Member {
            ty: ty(name),
            member: text(member),
        },
        _ => return Err(Unknown(UnknownPart::AttributePlace)),
    };
    let attributes = given.sources().map(|source| &*source.leak()).collect();
    let lowered = EntityAttributes::new(given.after, target).attributes(list(attributes));

    Ok(match &given.docs {
        Some(docs) => lowered.docs(docs.clone().leak()),
        None => lowered,
    })
}
