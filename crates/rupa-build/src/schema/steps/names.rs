//! The names in the steps, as a plan holds them.

use rupa_migrate::__core::custom::TypeName;
use rupa_migrate::__core::ir::TableRef;
use rupa_migrate::schema::{TypeKind, TypeRef};
use rupa_schema_syntax::ObjectName;
use syn::LitStr;

use crate::schema::UnknownPart;

/// A part of the syntax this version doesn't know, named for an error. The
/// parser is of the same version, so none is expected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Unknown(pub(crate) UnknownPart);

/// The text of `literal`.
///
/// A plan borrows its texts for the whole program, as one written in Rust
/// does from its literals. Here they are read from a file by a build script,
/// so they are leaked: it reads each migration once and ends.
pub(super) fn text(literal: &LitStr) -> &'static str {
    literal.value().leak()
}

/// `items`, borrowed for the whole program as [`text`] is.
pub(super) fn list<T>(items: Vec<T>) -> &'static [T] {
    items.leak()
}

pub(super) fn table(name: &ObjectName) -> TableRef {
    let table = text(&name.name);

    match &name.schema {
        Some(schema) => TableRef::with_schema(text(schema), table),
        None => TableRef::new(table),
    }
}

pub(super) fn ty(name: &ObjectName) -> TypeRef {
    let ty = TypeRef::named(text(&name.name));

    match &name.schema {
        Some(schema) => ty.in_schema(text(schema)),
        None => ty,
    }
}

pub(super) fn type_name(name: &ObjectName) -> TypeName {
    TypeName::new(
        name.schema.as_ref().map(text),
        text(&name.name),
        name.quoted().leak(),
    )
}

pub(super) fn kind(kind: rupa_schema_syntax::TypeKind) -> Result<TypeKind, Unknown> {
    match kind {
        rupa_schema_syntax::TypeKind::Enum => Ok(TypeKind::Enum),
        rupa_schema_syntax::TypeKind::Composite => Ok(TypeKind::Composite),
        _ => Err(Unknown(UnknownPart::TypeKind)),
    }
}
