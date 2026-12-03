//! `#[repository]` on an `impl Trait for Type` block: a hand-written
//! implementation or mock writes `async fn`, and each becomes the trait's
//! `RepoFuture` signature; a streamed method returns `impl Iterator` or
//! `impl Stream`, and becomes the trait's `RepoIter` or `RepoStream` one.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{ImplItem, ImplItemFn, ItemImpl, ReturnType};

use super::{lifetimes, streamed};
use crate::query::{Reader, streamed_return};

/// Rewrites every `async fn` of `item` into
/// `fn m<'rupa>(..) -> RepoFuture<'rupa, R> { RepoFuture::new(async move { .. }) }`,
/// with `'rupa` as the trait declares it, and every `fn` returning
/// `impl Iterator<Item = X>` or `impl Stream<Item = X>` into
/// `fn m<'rupa>(&'rupa self, ..) -> RepoIter<'rupa, X> { RepoIter::new({ .. }) }`
/// (or `RepoStream`). Other items are left alone.
pub fn rewrite(mut item: ItemImpl, ms: &TokenStream) -> TokenStream {
    let rupa = lifetimes::rupa();

    for it in &mut item.items {
        let ImplItem::Fn(f) = it else { continue };

        if f.sig.asyncness.take().is_none() {
            stream(f, ms);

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

/// Boxes the `impl Iterator` or `impl Stream` streamed method `f` returns,
/// as the trait declares it: only the receiver borrows for `'rupa`.
fn stream(f: &mut ImplItemFn, ms: &TokenStream) {
    let rupa = lifetimes::rupa();
    let ReturnType::Type(_, ty) = &f.sig.output else {
        return;
    };
    let Some((reader, item)) = streamed_return(ty) else {
        return;
    };
    let boxed = match reader {
        Reader::Iterator => quote!(#ms::RepoIter),
        Reader::Stream => quote!(#ms::RepoStream),
    };
    let output = syn::parse_quote!(-> #boxed<#rupa, #item>);
    let block = &f.block;

    f.block = syn::parse_quote!({ #boxed::new(#block) });
    f.sig.output = output;
    streamed::receiver(&mut f.sig);
}
