//! [`Mode`]: whether the repository is sync or async, and what that makes
//! of its connection and transactions.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};

use crate::query::Reader;

use super::method::Method;

/// Whether the repository is sync or async: its methods are all `async fn`
/// or all plain `fn` (`check_methods`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Sync,
    Async,
}

impl Mode {
    /// The repository's transaction methods: `open_tx`, `commit` and
    /// `rollback`, sync or async like its queries.
    pub(super) fn transactions(
        self,
        ms: &TokenStream,
        repo: &syn::Ident,
        vis: &syn::Visibility,
    ) -> TokenStream {
        let bound = self.bound(ms);
        let (asyncness, finish) = match self {
            Self::Sync => (quote!(), quote!(#ms::now)),
            Self::Async => (quote!(async), quote!(::core::convert::identity)),
        };
        let wait = (self == Self::Async).then(|| quote!(.await));
        let end = |end: &str| {
            let end = format_ident!("{end}");

            quote!(#finish(#ms::OpenTransaction::end_tx(self.0, #ms::TxEnd::#end)) #wait)
        };
        let commit = end("Commit");
        let rollback = end("Rollback");

        quote! {
            impl<__C: #bound> #repo<__C> {
                /// This repository on a new transaction opened on its
                /// connection, with `options` (the default when `None`); on a
                /// transaction, a savepoint. End it with `commit` or
                /// `rollback`; dropped, it rolls back.
                #vis #asyncness fn open_tx(
                    &self,
                    options: ::core::option::Option<#ms::TxOptions>,
                ) -> ::core::result::Result<#repo<<__C as #ms::Connection>::Tx<'_>>, <__C as #ms::Connection>::Error> {
                    let begun = #finish(#ms::Connection::begin_tx(&self.0, options.unwrap_or_default())) #wait;

                    begun.map(#repo)
                }
            }

            impl<__C: #ms::OpenTransaction + #bound> #repo<__C> {
                /// Commits the transaction this repository runs on.
                #vis #asyncness fn commit(self) -> ::core::result::Result<(), <__C as #ms::Connection>::Error> {
                    #commit
                }

                /// Rolls back the transaction this repository runs on.
                #vis #asyncness fn rollback(self) -> ::core::result::Result<(), <__C as #ms::Connection>::Error> {
                    #rollback
                }
            }
        }
    }

    /// The mode's marker type.
    pub(super) fn marker(self, ms: &TokenStream) -> TokenStream {
        match self {
            Self::Sync => quote!(#ms::Immediate),
            Self::Async => quote!(#ms::Awaited),
        }
    }

    /// Async when a method is `async fn`, or when every method returns
    /// `impl Stream`; sync otherwise (`check_methods` and
    /// `streamed::check_reader` reject the mixtures).
    pub(super) fn of(methods: &[Method]) -> Self {
        let awaits = methods.iter().any(|m| m.is_async);
        let blocks = methods
            .iter()
            .any(|m| !m.is_async && m.stream != Some(Reader::Stream));

        match awaits || !blocks {
            true => Self::Async,
            false => Self::Sync,
        }
    }

    /// The bound on the repository's connection: a sync repository runs on
    /// sync connections, an async one on every connection it can borrow
    /// across `.await`.
    pub(super) fn bound(self, ms: &TokenStream) -> TokenStream {
        match self {
            Self::Sync => quote!(#ms::Connection<Mode = #ms::Immediate>),
            Self::Async => quote!(#ms::Connection + ::core::marker::Sync),
        }
    }
}
