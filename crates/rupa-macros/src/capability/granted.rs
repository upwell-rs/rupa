//! The capabilities `#[entity(..)]` grants, and the impls each emits.

use proc_macro2::{Span, TokenStream};
use quote::{quote, quote_spanned};
use syn::Ident;
use syn::meta::ParseNestedMeta;
use syn::spanned::Spanned;

use super::own::{own_insertable, own_updatable};
use crate::model::Field;

/// One entity capability: its `#[entity(..)]` option and what it emits.
#[derive(Clone, Copy, PartialEq, Eq)]
enum EntityCapability {
    Get,
    Insert,
    Update,
    UpdateColumns,
    Delete,
}

impl EntityCapability {
    const ALL: [Self; 5] = [
        Self::Get,
        Self::Insert,
        Self::Update,
        Self::UpdateColumns,
        Self::Delete,
    ];

    fn option(self) -> &'static str {
        match self {
            Self::Get => "get",
            Self::Insert => "insert",
            Self::Update => "update",
            Self::UpdateColumns => "update_columns",
            Self::Delete => "delete",
        }
    }

    /// Its marker trait; `update` has none, an update shape needing no
    /// capability.
    fn trait_name(self) -> Option<&'static str> {
        match self {
            Self::Get => Some("CanGet"),
            Self::Insert => Some("CanInsert"),
            Self::Update => None,
            Self::UpdateColumns => Some("CanUpdateColumns"),
            Self::Delete => Some("CanDelete"),
        }
    }
}

/// The capabilities an entity grants, each with the span of its option.
#[derive(Default)]
pub(crate) struct EntityCapabilities(Vec<(EntityCapability, Span)>);

impl EntityCapabilities {
    /// Records `m` if it is a capability option; `false` leaves it to the
    /// caller. A capability is a bare flag, given at most once.
    pub(crate) fn parse(&mut self, m: &ParseNestedMeta<'_>) -> syn::Result<bool> {
        let Some(capability) = EntityCapability::ALL
            .into_iter()
            .find(|c| m.path.is_ident(c.option()))
        else {
            return Ok(false);
        };

        if !m.input.is_empty() && !m.input.peek(syn::Token![,]) {
            return Err(m.error(format!(
                "`{}` is a flag and takes no value",
                capability.option()
            )));
        }

        if self.0.iter().any(|(c, _)| *c == capability) {
            return Err(m.error(format!("`{}` is given twice", capability.option())));
        }

        self.0.push((capability, m.path.span()));

        Ok(true)
    }

    /// One `impl Can* for #ident {}` per granted capability, spanned at its
    /// option, and the entity's own write shapes: `Insertable<Self>` for
    /// `insert`, `Updatable<Self>` for `update`.
    pub(crate) fn impls(&self, ms: &TokenStream, ident: &Ident, fields: &[Field]) -> TokenStream {
        self.0
            .iter()
            .map(|(c, span)| {
                let marker = c.trait_name().map(|name| {
                    let name = Ident::new(name, *span);

                    quote_spanned!(*span=> impl #ms::#name for #ident {})
                });
                let shape = match c {
                    EntityCapability::Insert => own_insertable(ms, ident, *span, fields),
                    EntityCapability::Update => own_updatable(ms, ident, *span, fields),
                    _ => TokenStream::new(),
                };

                quote!(#marker #shape)
            })
            .collect()
    }
}

/// The capability options, for `#[entity(..)]`'s unknown-option error.
pub(crate) const OPTIONS: &str = "`get`, `insert`, `update`, `update_columns`, `delete`";
