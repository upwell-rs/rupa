//! What a Rust migration root says of the migration: how its type executes,
//! and its `schema_change!`.

use rupa_schema_syntax::SchemaChange;
use syn::{ImplItem, Item, Type};

use super::Error;
use crate::SourcePosition;

const PLANNED: &str = "PlannedMigration";
const SCRIPTED: &str = "Migration";
const DOWN: &str = "down";

/// How a Rust migration root's type executes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Kind {
    /// It implements `PlannedMigration` at the root's top level, by hand or
    /// through `schema_change!`. Planned migrations are identified by their
    /// plan, which is exactly what runs, so they need no isolation from
    /// shared application code; their down plan comes from that impl.
    pub(super) planned: bool,
    /// Its `Migration` impl defines `down`: the migration is reversible.
    pub(super) down: bool,
}

/// What a migration root says of the migration.
#[derive(Debug, Default)]
pub(super) struct Root {
    /// How its type executes.
    pub(super) kind: Kind,
    /// Its `schema_change!`, which makes it a planned one.
    pub(super) change: Option<Box<SchemaChange>>,
}

/// What the migration root whose type is `name` says of the migration, from
/// its top-level impls or its `schema_change!`.
pub(super) fn root(logical: &str, source: &str, name: &str) -> Result<Root, Error> {
    let unread = |error| Error::parse(logical, error);
    let file = syn::parse_file(source).map_err(unread)?;
    let change = rupa_schema_syntax::find(&file).map_err(unread)?;
    let mut kind = Kind::default();
    let mut scripted = false;

    for item in &file.items {
        let Item::Impl(item) = item else {
            continue;
        };
        let Some((_, path, _)) = &item.trait_ else {
            continue;
        };
        let Type::Path(self_ty) = item.self_ty.as_ref() else {
            continue;
        };

        if !self_ty
            .path
            .segments
            .last()
            .is_some_and(|s| s.ident == name)
        {
            continue;
        }

        match path.segments.last().map(|s| s.ident.to_string()).as_deref() {
            Some(PLANNED) => kind.planned = true,
            Some(SCRIPTED) => {
                scripted = true;
                kind.down |= item.items.iter().any(
                    |item| matches!(item, ImplItem::Fn(function) if function.sig.ident == DOWN),
                );
            }
            _ => {}
        }
    }

    if let Some(change) = &change {
        kind.planned = true;

        if change.ident != name {
            return Err(Error::ChangeName {
                path: logical.to_owned(),
                at: SourcePosition::of(change.ident.span()),
                found: change.ident.to_string(),
                expected: name.to_owned(),
            });
        }
    }

    if kind.planned && scripted {
        return Err(Error::MixedKinds(logical.to_owned()));
    }

    Ok(Root {
        kind,
        change: change.map(Box::new),
    })
}
