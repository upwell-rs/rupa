//! Streamed repository methods: `fn m(&self, ..) -> impl Iterator<Item =
//! Result<X, E>>` in a sync repository, `impl Stream` in an async one.
//!
//! The trait declares them boxed (`RepoIter` / `RepoStream` borrowing
//! `'rupa`, the receiver's lifetime), so it stays dyn-compatible, and it is
//! implemented on every connection. Through the trait (`Arc<dyn Trait>`,
//! generic code, `repo.tx(&tx)`) a streamed method reads the connection's
//! `DynPortal`, which pools, `SingleConnection`, `Database` and
//! `BoxExecutor` lend too; one without (`Blocking`, or a sync connection
//! under an async repository) yields a single `TxError::CannotStream` and
//! ends.
//!
//! `{Trait}Repo<C>` also has unboxed inherent twins, which exist only where
//! `C` streams: a method-level `where C: Portal` (sync) or
//! `C: PortalConnection` (async, sync connections included) gives
//! `Blocking` its "can't stream rows" error at the call, at compile time.

use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{ItemTrait, ReturnType, Signature as FnSignature, TraitItem, Type};

use super::{Method, Mode, Target, emitted_signature, lifetimes, query};
use crate::query::{Reader, streamed_return};

/// `Some` for a streamed method's return type `ret`: the reader, and `X`
/// and `E` of its `Result<X, E>` items.
pub(super) fn parts(f: &syn::TraitItemFn, ret: &Type) -> syn::Result<Option<(Reader, Type, Type)>> {
    let Some((reader, item)) = streamed_return(ret) else {
        return Ok(None);
    };

    if let Some(asyncness) = f.sig.asyncness {
        return Err(syn::Error::new_spanned(
            asyncness,
            format!(
                "a streamed method is a plain `fn`: it returns the `impl {}` at once, \
                 and reads rows while it is polled",
                reader.name()
            ),
        ));
    }

    let Some((ok, err)) = super::result_parts(item) else {
        return Err(syn::Error::new_spanned(
            item,
            format!(
                "a streamed method yields `Result<T, E>` items, with `E: From<rupa::DatabaseError>`: \
                 `impl {}<Item = Result<T, E>>`",
                reader.name()
            ),
        ));
    };

    Ok(Some((reader, ok, err)))
}

/// Rejects a streamed method whose reader doesn't match the repository's
/// mode: a sync repository streams with `impl Iterator`, an async one with
/// `impl Stream`.
pub(super) fn check_reader(methods: &[Method], mode: Mode) -> syn::Result<()> {
    let expected = match mode {
        Mode::Sync => Reader::Iterator,
        Mode::Async => Reader::Stream,
    };
    let Some(m) = methods
        .iter()
        .find(|m| m.stream.is_some_and(|r| r != expected))
    else {
        return Ok(());
    };
    let message = match mode {
        Mode::Sync => {
            "`impl Stream` is for async repositories, whose methods are `async fn`; \
             a sync repository streams with `impl Iterator`"
        }
        Mode::Async => {
            "an async repository streams with `impl Stream`: `impl Iterator` would block \
             while it reads rows"
        }
    };

    Err(syn::Error::new_spanned(&m.item.sig.output, message))
}

/// Declares each streamed method of `tr` as `fn m<'rupa>(&'rupa self, ..)
/// -> RepoIter<'rupa, Result<X, E>>` (or `RepoStream`). Only the receiver
/// is tied to `'rupa`: the query owns its arguments once built.
pub(super) fn rewrite(tr: &mut ItemTrait, methods: &[Method], ms: &TokenStream) {
    let rupa = lifetimes::rupa();

    for it in &mut tr.items {
        let TraitItem::Fn(f) = it else { continue };
        let Some(m) = methods.iter().find(|m| m.item.sig.ident == f.sig.ident) else {
            continue;
        };
        let Some(reader) = m.stream else { continue };
        let (ok, err) = (&m.ok, &m.err);
        let boxed = match reader {
            Reader::Iterator => quote!(#ms::RepoIter),
            Reader::Stream => quote!(#ms::RepoStream),
        };

        receiver(&mut f.sig);
        f.sig.output = syn::parse_quote!(-> #boxed<#rupa, ::core::result::Result<#ok, #err>>);
    }
}

/// Declares `'rupa` first on `sig` and borrows the receiver for it.
pub(super) fn receiver(sig: &mut FnSignature) {
    let rupa = lifetimes::rupa();

    if let Some(syn::FnArg::Receiver(r)) = sig.inputs.first_mut() {
        if let Some((_, lifetime)) = &mut r.reference {
            *lifetime = Some(rupa.clone());
        }

        *r.ty = syn::parse_quote!(&#rupa Self);
    }

    sig.generics.params.insert(
        0,
        syn::GenericParam::Lifetime(syn::LifetimeParam::new(rupa)),
    );
}

/// The inherent twin of streamed method `m` on `{Trait}Repo<__C>`: the
/// unboxed `impl Iterator` or `impl Stream`, where `__C` streams.
pub(super) fn inherent_fn(
    tr: &ItemTrait,
    m: &Method,
    reader: Reader,
    ms: &TokenStream,
    visibility: &syn::Visibility,
) -> syn::Result<TokenStream> {
    let mut sig = emitted_signature(tr, m).clone();
    let span = m.item.sig.span();
    let rupa = lifetimes::rupa();
    let query = query(m, ms)?;
    let (run, streams, what) = match reader {
        Reader::Iterator => (quote!(#ms::rows), quote!(#ms::SyncPortal), "iterator"),
        Reader::Stream => (quote!(#ms::stream), quote!(#ms::PortalConnection), "stream"),
    };
    let ReturnType::Type(_, declared) = &m.item.sig.output else {
        unreachable!("a streamed method declares its `impl Iterator` or `impl Stream`");
    };
    let doc = format!(
        "[`{}::{}`], returning an unboxed {what}. Only a repository on a transaction or a checked-out connection streams.",
        tr.ident, sig.ident
    );

    sig.output = syn::parse_quote!(-> #declared + use<#rupa, __C>);
    sig.generics
        .make_where_clause()
        .predicates
        .push(syn::parse_quote!(__C: #streams));

    let body = quote! {
        let __query = { #query };
        #run(&self.0, __query)
    };

    Ok(quote_spanned! {span=>
        #[doc = #doc]
        #[allow(clippy::clone_on_copy)]
        #visibility #sig {
            #body
        }
    })
}

/// The body of streamed method `m` in a trait implementation: the
/// target connection's `DynPortal` streams the query, boxed. Without a
/// portal the result is one `CannotStream` error.
pub(super) fn trait_body(
    m: &Method,
    reader: Reader,
    target: Target,
    ms: &TokenStream,
) -> syn::Result<TokenStream> {
    let query = query(m, ms)?;
    let portal = match (target, reader) {
        (Target::Repo, Reader::Iterator) => quote!(#ms::Connection::sync_portal(&self.0)),
        (Target::Repo, Reader::Stream) => quote!(#ms::Connection::async_portal(&self.0)),
        (Target::Borrowed, _) => {
            quote!(#ms::DynConnection::portal_dyn(#ms::RepoOn::connection(self)))
        }
    };
    let run = match reader {
        Reader::Iterator => quote!(#ms::RepoIter::new(#ms::rows_dyn(#portal, __query))),
        Reader::Stream => quote!(#ms::RepoStream::new(#ms::stream_dyn(#portal, __query))),
    };

    Ok(quote! {
        let __query = { #query };
        #run
    })
}
