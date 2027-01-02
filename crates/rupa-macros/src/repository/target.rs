//! [`Target`]: the connection an implementation runs its queries on, and
//! the calls it makes on it.

use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::Type;
use syn::spanned::Spanned;

use crate::query::respan;

use super::Mode;

/// What an implementation runs its queries on.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Target {
    /// The generated repository's own connection.
    Repo,
    /// The borrowed `&dyn DynConnection` of a `RepoOn`.
    Borrowed,
}

impl Target {
    /// Runs `__query` on the target's connection: its result in sync mode, a
    /// future of it in async mode.
    pub(super) fn complete(self, mode: Mode, ms: &TokenStream) -> TokenStream {
        match (self, mode) {
            (Self::Repo, Mode::Sync) => quote!(#ms::complete_now(&self.0, __query)),
            (Self::Repo, Mode::Async) => quote!(#ms::Connection::complete(&self.0, __query)),
            (Self::Borrowed, Mode::Sync) => {
                quote!(#ms::complete_dyn(#ms::RepoOn::connection(self), __query))
            }
            (Self::Borrowed, Mode::Async) => {
                quote!(#ms::complete_dyn_awaited(#ms::RepoOn::connection(self), __query))
            }
        }
    }

    /// Runs `__query`, begun for a method that writes and returns a `result`,
    /// on the target's connection: its result in sync mode, a future of it in
    /// async mode.
    pub(super) fn run(self, mode: Mode, ms: &TokenStream, result: &Type) -> TokenStream {
        let span = result.span();
        let ms = respan(ms, span);

        match (self, mode) {
            (Self::Repo, Mode::Sync) => quote_spanned!(span=> #ms::Run::run_now(__query, &self.0)),
            (Self::Repo, Mode::Async) => quote_spanned!(span=> #ms::Run::run(__query, &self.0)),
            (Self::Borrowed, Mode::Sync) => {
                quote_spanned!(span=> #ms::Run::run_dyn(__query, #ms::RepoOn::connection(self)))
            }
            (Self::Borrowed, Mode::Async) => quote_spanned! {span=>
                #ms::Run::run_dyn_awaited(__query, #ms::RepoOn::connection(self))
            },
        }
    }

    /// Converts the target's error into the method's `err`.
    pub(super) fn error(self, ms: &TokenStream, err: &Type) -> TokenStream {
        match self {
            Self::Repo => {
                quote!(|e| <#err as ::core::convert::From<#ms::DatabaseError>>::from(#ms::ExecError::into_error(e)))
            }
            Self::Borrowed => quote!(<#err as ::core::convert::From<#ms::DatabaseError>>::from),
        }
    }
}
