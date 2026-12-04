//! `#[repository]` on an `impl Trait for Type` block: a hand-written
//! implementation or mock writes `async fn`, and each becomes the trait's
//! `RepoFuture` signature; a streamed method returns `impl Iterator` or
//! `impl Stream`, and becomes the trait's `RepoIter` or `RepoStream` one,
//! and an awaited one (`async fn` returning `Result<impl Stream, O>`)
//! returns a `RepoFuture` of a `RepoStream`.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Block, ImplItem, ImplItemFn, ItemImpl, ReturnType, Type};

use super::{lifetimes, result_parts, streamed};
use crate::query::{Reader, streamed_return};

/// Rewrites every `async fn` of `item` into
/// `fn m<'rupa>(..) -> RepoFuture<'rupa, R> { RepoFuture::new(async move { .. }) }`,
/// with `'rupa` as the trait declares it, and every `fn` returning
/// `impl Iterator<Item = X>` or `impl Stream<Item = X>` into
/// `fn m<'rupa>(&'rupa self, ..) -> RepoIter<'rupa, X> { RepoIter::new({ .. }) }`
/// (or `RepoStream`). An `async fn` returning `Result<impl Stream<Item =
/// X>, O>` returns `RepoFuture<'rupa, Result<RepoStream<'rupa, X>, O>>`.
/// Other items are left alone.
pub fn rewrite(mut item: ItemImpl, ms: &TokenStream) -> TokenStream {
    let rupa = lifetimes::rupa();

    for it in &mut item.items {
        let ImplItem::Fn(f) = it else { continue };

        if f.sig.asyncness.take().is_none() {
            stream(f, ms);

            continue;
        }

        let block = &f.block;
        let (output, block): (TokenStream, Block) = match opened(&f.sig.output) {
            Some((item, opens)) => (
                quote!(::core::result::Result<#ms::RepoStream<#rupa, #item>, #opens>),
                syn::parse_quote!({
                    #ms::RepoFuture::new(async move {
                        let __opened: ::core::result::Result<_, #opens> = async move #block.await;

                        __opened.map(#ms::RepoStream::new)
                    })
                }),
            ),
            None => (
                match &f.sig.output {
                    ReturnType::Default => quote!(()),
                    ReturnType::Type(_, ty) => quote!(#ty),
                },
                syn::parse_quote!({ #ms::RepoFuture::new(async move #block) }),
            ),
        };

        lifetimes::unify(&mut f.sig);
        f.sig.output = syn::parse_quote!(-> #ms::RepoFuture<#rupa, #output>);
        f.block = block;
    }

    quote!(#item)
}

/// `X` and `O` of an awaited streamed method's `Result<impl Stream<Item =
/// X>, O>`.
fn opened(output: &ReturnType) -> Option<(Type, Type)> {
    let ReturnType::Type(_, ty) = output else {
        return None;
    };
    let (stream, opens) = result_parts(ty)?;
    let (Reader::Stream, item) = streamed_return(&stream)? else {
        return None;
    };

    Some((item.clone(), opens))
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
