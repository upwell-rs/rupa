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
//! A streamed method can open its result before it is read, by reading
//! the first row; the row is decoded then and yielded first, so a decode
//! error stays an item:
//!
//! - An async repository's `async fn m(&self, ..) -> Result<impl
//!   Stream<Item = Result<X, E>>, O>` opens it when awaited: the trait
//!   declares `fn m<'rupa>(..) -> RepoFuture<'rupa, Result<RepoStream<'rupa,
//!   ..>, O>>` (every input lifetime `'rupa`, as for other `async fn`s),
//!   and an error opening the result (`Busy`, a statement or checkout
//!   error, `CannotStream`) is the `Err` (`open_stream`, `open_stream_dyn`).
//! - `async fn m(&self, ..) -> impl Stream<Item = Result<X, E>>` opens it
//!   when awaited too, as `RepoFuture<'rupa, RepoStream<'rupa, ..>>`; with
//!   no `Result` to carry it, an error opening the result is the stream's
//!   only item (`open_stream_inline`, `open_stream_inline_dyn`).
//! - A sync repository's `fn m(&self, ..) -> Result<impl Iterator<Item =
//!   Result<X, E>>, O>` opens it when called, as `Result<RepoIter<'rupa,
//!   ..>, O>`, with the error opening it the `Err` (`open_rows`,
//!   `open_rows_dyn`).
//!
//! A plain `fn` returning `Result<impl Stream, O>` is refused: it can't
//! read the first row without awaiting.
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

/// What a streamed method's signature says.
pub(super) struct Parts {
    /// How its result is read.
    pub(super) reader: Reader,
    /// `X` of its `Result<X, E>` items.
    pub(super) ok: Type,
    /// `E` of its `Result<X, E>` items.
    pub(super) err: Type,
    /// `O` of a `Result<impl Iterator<..>, O>` or `Result<impl Stream<..>,
    /// O>`, which opens the result when called or awaited.
    pub(super) opens: Option<Type>,
}

/// `Some` for a streamed method's return type `ret`: an `impl Iterator` or
/// `impl Stream`, or a `Result<impl Iterator, O>` / `Result<impl Stream,
/// O>`, which opens the result before it is read.
pub(super) fn parts(f: &syn::TraitItemFn, ret: &Type) -> syn::Result<Option<Parts>> {
    let opened = super::result_parts(ret).filter(|(items, _)| streamed_return(items).is_some());
    let (ret, opens) = match &opened {
        Some((items, opens)) => (items, Some(opens.clone())),
        None => (ret, None),
    };
    let Some((reader, item)) = streamed_return(ret) else {
        return Ok(None);
    };

    if let (None, Some(_), Reader::Stream) = (f.sig.asyncness, &opens, reader) {
        return Err(syn::Error::new_spanned(
            &f.sig.output,
            "a plain `fn` can't open a `Stream`: opening it reads the first row, which awaits. \
             In an async repository, write `async fn` to open it when awaited, or return the \
             bare `impl Stream`, opened when it is first polled",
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

    Ok(Some(Parts {
        reader,
        ok,
        err,
        opens,
    }))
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
/// -> RepoIter<'rupa, Result<X, E>>` (or `RepoStream`), wrapped in
/// `Result<_, O>` when it opens its result, and in a `RepoFuture` when it
/// is an `async fn`. Only the receiver of a plain `fn` is tied to
/// `'rupa`, since the query owns its arguments once built; an `async fn`
/// ties every input lifetime, as other `async fn`s do.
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
        let items = quote!(#boxed<#rupa, ::core::result::Result<#ok, #err>>);
        let items = match &m.opens {
            Some(opens) => quote!(::core::result::Result<#items, #opens>),
            None => items,
        };

        if m.is_async {
            f.sig.asyncness = None;
            lifetimes::unify(&mut f.sig);
            f.sig.output = syn::parse_quote!(-> #ms::RepoFuture<#rupa, #items>);

            continue;
        }

        receiver(&mut f.sig);
        f.sig.output = syn::parse_quote!(-> #items);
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
        "[`{}::{}`], returning an unboxed {what}.",
        tr.ident, sig.ident
    );
    let err = &m.err;
    let items = m
        .opens
        .as_ref()
        .and_then(|_| super::result_parts(declared))
        .map_or_else(|| (**declared).clone(), |(items, _)| items);
    let items = quote!(#items + use<#rupa, __C>);
    let (output, open): (Type, TokenStream) = match (m.is_async, &m.opens) {
        (true, Some(opens)) => (
            syn::parse_quote! {
                impl #ms::Future<Output = ::core::result::Result<#items, #opens>> + use<#rupa, __C>
            },
            quote!(#ms::open_stream::<_, _, #err, #opens>(&self.0, __query)),
        ),
        (true, None) => (
            syn::parse_quote!(impl #ms::Future<Output = #items> + use<#rupa, __C>),
            quote!(#ms::open_stream_inline::<_, _, #err>(&self.0, __query)),
        ),
        (false, Some(opens)) => (
            syn::parse_quote!(::core::result::Result<#items, #opens>),
            quote!(#ms::open_rows::<_, _, #err, #opens>(&self.0, __query)),
        ),
        (false, None) => (syn::parse_quote!(#items), quote!(#run(&self.0, __query))),
    };
    let body = quote! {
        let __query = { #query };
        #open
    };

    sig.output = syn::parse_quote!(-> #output);
    sig.generics
        .make_where_clause()
        .predicates
        .push(syn::parse_quote!(__C: #streams));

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
/// portal the result is one `CannotStream` error, or the `Err` of a method
/// returning `Result<impl Iterator, O>` or `Result<impl Stream, O>`.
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
    let err = &m.err;
    let run = match (reader, m.is_async, &m.opens) {
        (Reader::Stream, true, Some(opens)) => quote! {
            let __portal = #portal;

            #ms::RepoFuture::new(async move {
                #ms::open_stream_dyn::<_, #err, #opens>(__portal, __query)
                    .await
                    .map(#ms::RepoStream::new)
            })
        },
        (Reader::Stream, true, None) => quote! {
            let __portal = #portal;

            #ms::RepoFuture::new(async move {
                #ms::RepoStream::new(#ms::open_stream_inline_dyn::<_, #err>(__portal, __query).await)
            })
        },
        (Reader::Iterator, false, Some(opens)) => quote! {
            #ms::open_rows_dyn::<_, #err, #opens>(#portal, __query).map(#ms::RepoIter::new)
        },
        (Reader::Iterator, ..) => quote!(#ms::RepoIter::new(#ms::rows_dyn(#portal, __query))),
        (Reader::Stream, ..) => quote!(#ms::RepoStream::new(#ms::stream_dyn(#portal, __query))),
    };

    Ok(quote! {
        let __query = { #query };
        #run
    })
}
