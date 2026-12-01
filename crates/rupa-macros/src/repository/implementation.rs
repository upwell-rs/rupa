//! `#[repository]` on an `impl Trait for Type` block: a hand-written
//! implementation or mock writes `async fn`, and each becomes the trait's
//! `RepoFuture` signature.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{ImplItem, ItemImpl, ReturnType};

use super::lifetimes;

/// Rewrites every `async fn` of `item` into
/// `fn m<'rupa>(..) -> RepoFuture<'rupa, R> { RepoFuture::new(async move { .. }) }`,
/// with `'rupa` as the trait declares it. Other items are left alone.
pub fn rewrite(mut item: ItemImpl, ms: &TokenStream) -> TokenStream {
    let rupa = lifetimes::rupa();

    for it in &mut item.items {
        let ImplItem::Fn(f) = it else { continue };

        if f.sig.asyncness.take().is_none() {
            continue;
        }

        let output = match &f.sig.output {
            ReturnType::Default => quote!(()),
            ReturnType::Type(_, ty) => quote!(#ty),
        };
        let block = &f.block;

        lifetimes::unify(&mut f.sig);
        f.sig.output = syn::parse_quote!(-> #ms::RepoFuture<#rupa, #output>);
        f.block = syn::parse_quote!({ #ms::RepoFuture::new(async move #block) });
    }

    quote!(#item)
}
