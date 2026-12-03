//! Table permissions: the `get`, `insert`, `update_columns` and `delete`
//! options of `#[entity(..)]`, each emitting one marker trait impl on the
//! entity.

use proc_macro2::{Span, TokenStream};
use quote::quote_spanned;
use syn::Ident;
use syn::meta::ParseNestedMeta;
use syn::spanned::Spanned;

/// One table permission: its `#[entity(..)]` option and its trait.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Permission {
    Get,
    Insert,
    UpdateColumns,
    Delete,
}

impl Permission {
    const ALL: [Self; 4] = [Self::Get, Self::Insert, Self::UpdateColumns, Self::Delete];

    fn option(self) -> &'static str {
        match self {
            Self::Get => "get",
            Self::Insert => "insert",
            Self::UpdateColumns => "update_columns",
            Self::Delete => "delete",
        }
    }

    fn trait_name(self) -> &'static str {
        match self {
            Self::Get => "CanGet",
            Self::Insert => "CanInsert",
            Self::UpdateColumns => "CanUpdateColumns",
            Self::Delete => "CanDelete",
        }
    }
}

/// The permissions an entity grants, each with the span of its option.
#[derive(Default)]
pub(crate) struct Permissions(Vec<(Permission, Span)>);

impl Permissions {
    /// Records `m` if it is a permission option; `false` leaves it to the
    /// caller. A permission is a bare flag, given at most once.
    pub(crate) fn parse(&mut self, m: &ParseNestedMeta<'_>) -> syn::Result<bool> {
        let Some(permission) = Permission::ALL
            .into_iter()
            .find(|p| m.path.is_ident(p.option()))
        else {
            return Ok(false);
        };

        if !m.input.is_empty() && !m.input.peek(syn::Token![,]) {
            return Err(m.error(format!(
                "`{}` is a flag and takes no value",
                permission.option()
            )));
        }

        if self.0.iter().any(|(p, _)| *p == permission) {
            return Err(m.error(format!("`{}` is given twice", permission.option())));
        }

        self.0.push((permission, m.path.span()));

        Ok(true)
    }

    /// One `impl Can* for #ident {}` per granted permission, spanned at its
    /// option.
    pub(crate) fn impls(&self, ms: &TokenStream, ident: &Ident) -> TokenStream {
        self.0
            .iter()
            .map(|(p, span)| {
                let name = Ident::new(p.trait_name(), *span);

                quote_spanned!(*span=> impl #ms::#name for #ident {})
            })
            .collect()
    }
}

/// The permission options, for `#[entity(..)]`'s unknown-option error.
pub(crate) const OPTIONS: &str = "`get`, `insert`, `update_columns`, `delete`";
