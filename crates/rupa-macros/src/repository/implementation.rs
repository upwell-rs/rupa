//! `#[repository]` on an `impl Trait for Type` block: a hand-written
//! implementation or mock writes `async fn`, and each becomes the trait's
//! `RepoFuture` signature; a streamed method returns `impl Iterator` or
//! `impl Stream`, and becomes the trait's `RepoIter` or `RepoStream` one
//! (in a `Result` when it returns `Result<impl Iterator, O>`), and an
//! awaited one (`async fn` returning `impl Stream` or
//! `Result<impl Stream, O>`) returns a `RepoFuture` of it.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Block, ImplItem, ImplItemFn, ItemImpl, ReturnType, Type};

use super::{lifetimes, result_parts};
use crate::query::{Reader, streamed_return};

/// Rewrites every `async fn` of `item` into
/// `fn m<'rupa>(..) -> RepoFuture<'rupa, R> { RepoFuture::new(async move { .. }) }`,
/// with `'rupa` as the trait declares it, and every `fn` returning
/// `impl Iterator<Item = X>` or `impl Stream<Item = X>` into
/// `fn m<'rupa>(&'rupa self, ..) -> RepoIter<'rupa, X> { RepoIter::new({ .. }) }`
/// (or `RepoStream`), or `Result<RepoIter<'rupa, X>, O>` for one returning
/// `Result<impl Iterator<Item = X>, O>`. An `async fn` returning
/// `Result<impl Stream<Item = X>, O>` returns `RepoFuture<'rupa,
/// Result<RepoStream<'rupa, X>, O>>`, and one returning a bare
/// `impl Stream<Item = X>` returns `RepoFuture<'rupa, RepoStream<'rupa,
/// X>>`. Other items are left alone.
pub fn rewrite(mut item: ItemImpl, ms: &TokenStream) -> TokenStream {
    let rupa = lifetimes::rupa();

    for it in &mut item.items {
        let ImplItem::Fn(f) = it else { continue };

        if f.sig.asyncness.take().is_none() {
            stream(f, ms);

            continue;
        }

        let block = &f.block;
        let (output, block): (TokenStream, Block) = match streamed(&f.sig.output) {
            Some((Reader::Stream, item, Some(opens))) => (
                quote!(::core::result::Result<#ms::RepoStream<#rupa, #item>, #opens>),
                syn::parse_quote!({
                    #ms::RepoFuture::new(async move {
                        let __opened: ::core::result::Result<_, #opens> = async move #block.await;

                        __opened.map(#ms::RepoStream::new)
                    })
                }),
            ),
            Some((Reader::Stream, item, None)) => (
                quote!(#ms::RepoStream<#rupa, #item>),
                syn::parse_quote!({
                    #ms::RepoFuture::new(async move {
                        #ms::RepoStream::new(async move #block.await)
                    })
                }),
            ),
            _ => (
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

/// The reader and `X` of a streamed method's `impl Iterator<Item = X>` or
/// `impl Stream<Item = X>`, with `O` when it returns `Result<impl .., O>`.
fn streamed(output: &ReturnType) -> Option<(Reader, Type, Option<Type>)> {
    let ReturnType::Type(_, ty) = output else {
        return None;
    };
    let (items, opens) = match result_parts(ty) {
        Some((items, opens)) => (items, Some(opens)),
        None => ((**ty).clone(), None),
    };
    let (reader, item) = streamed_return(&items)?;

    Some((reader, item.clone(), opens))
}

/// Boxes the `impl Iterator` or `impl Stream` streamed method `f` returns,
/// as the trait declares it: every input lifetime is `'rupa`, so the result
/// may borrow the arguments as well as the receiver. One returning
/// `Result<impl Iterator, O>` boxes the `Ok`; its body runs in a closure, so
/// `return` and `?` keep their meaning.
fn stream(f: &mut ImplItemFn, ms: &TokenStream) {
    let rupa = lifetimes::rupa();
    let Some((reader, item, opens)) = streamed(&f.sig.output) else {
        return;
    };
    let boxed = match reader {
        Reader::Iterator => quote!(#ms::RepoIter),
        Reader::Stream => quote!(#ms::RepoStream),
    };
    let block = &f.block;

    (f.sig.output, f.block) = match opens {
        Some(opens) => (
            syn::parse_quote!(-> ::core::result::Result<#boxed<#rupa, #item>, #opens>),
            syn::parse_quote!({
                #[allow(clippy::redundant_closure_call)]
                let __opened = (move || -> ::core::result::Result<_, #opens> #block)();

                __opened.map(#boxed::new)
            }),
        ),
        None => (
            syn::parse_quote!(-> #boxed<#rupa, #item>),
            syn::parse_quote!({ #boxed::new(#block) }),
        ),
    };
    lifetimes::unify(&mut f.sig);
}
