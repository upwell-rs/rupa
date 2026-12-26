//! The bodies of the implementation's methods: the query each one builds,
//! and how it is run.

use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::ItemTrait;
use syn::spanned::Spanned;

use crate::query::{Signature, query_body};

use super::statics::Static;
use super::written::Written;
use super::{Method, Mode, Target, emitted_signature, lifetimes, streamed};

/// The query-building block of `m`: its `#[query]` turned into builder calls.
pub(super) fn query(m: &Method, ms: &TokenStream) -> syn::Result<TokenStream> {
    let mut sig = Signature::from_sig(&m.item.sig, &m.attr)?;

    match m.stream {
        Some(_) => sig.stream(&m.ok),
        None => sig.result = m.ok.clone(),
    }

    query_body(ms, &m.attr, &sig)
}

/// The statement that makes `__query`, what each call of `m`, which streams
/// nothing, runs, before anything is awaited; and what completes it on the
/// target's connection.
pub(super) fn per_call(
    m: &Method,
    mode: Mode,
    target: Target,
    ms: &TokenStream,
) -> syn::Result<(TokenStream, TokenStream)> {
    let mut sig = Signature::from_sig(&m.item.sig, &m.attr)?;

    sig.result = m.ok.clone();

    Ok(match Written::of(m, &sig)? {
        Some(written) => (written.begin(ms), target.run(mode, ms, &m.ok)),
        None => {
            let query = query_body(ms, &m.attr, &sig)?;

            (quote!(let __query = { #query };), target.complete(mode, ms))
        }
    })
}

/// The implementation of one trait method, with the body [`method_body`]
/// gives it.
pub(super) fn method_impl(
    tr: &ItemTrait,
    m: &Method,
    mode: Mode,
    target: Target,
    ms: &TokenStream,
    repo: &syn::Ident,
) -> syn::Result<TokenStream> {
    let emitted = emitted_signature(tr, m);
    let span = m.item.sig.span();
    let (clones, body) = method_body(tr, m, mode, target, ms, repo)?;
    let allow = match clones {
        Clones::Allowed => Some(quote_spanned!(span=> #[allow(clippy::clone_on_copy)])),
        Clones::Absent => None,
    };

    Ok(quote_spanned! {span=>
        #allow
        #emitted {
            #body
        }
    })
}

/// Whether a method's body may clone its arguments, which the lint on
/// cloning a `Copy` value then has to allow.
enum Clones {
    Allowed,
    Absent,
}

/// The body of one trait method: build the query, then run it on the
/// target's connection. On the repository type, an async method boxes the
/// future of its unboxed inherent twin (`inherent_fn`) instead. A streamed
/// method reads the target's portal (`streamed::trait_body`).
fn method_body(
    tr: &ItemTrait,
    m: &Method,
    mode: Mode,
    target: Target,
    ms: &TokenStream,
    repo: &syn::Ident,
) -> syn::Result<(Clones, TokenStream)> {
    if let Some(reader) = m.stream {
        return Ok((
            Clones::Allowed,
            streamed::trait_body(m, reader, target, ms)?,
        ));
    }

    if (mode, target) == (Mode::Async, Target::Repo) {
        let name = &emitted_signature(tr, m).ident;
        let args = Signature::from_sig(&m.item.sig, &m.attr)?
            .params
            .into_iter()
            .map(|(arg, _)| arg);
        let body = quote!(#ms::RepoFuture::new(#repo::#name(self, #(#args),*)));

        return Ok((Clones::Absent, body));
    }

    let error = target.error(ms, &m.err);

    if let Some(built) = Static::of(tr, m, ms)? {
        return Ok((Clones::Absent, built.body(mode, target, ms, &error)));
    }

    let (begin, complete) = per_call(m, mode, target, ms)?;
    let body = match mode {
        Mode::Sync => quote!(#complete.map_err(#error)),
        Mode::Async => {
            quote!(#ms::RepoFuture::new(async move { #complete.await.map_err(#error) }))
        }
    };

    Ok((
        Clones::Allowed,
        quote! {
            #begin
            #body
        },
    ))
}

/// The inherent twin of the async method `m` on `{Trait}Repo<__C>`: the same
/// name and parameters, returning an unboxed future that captures only
/// `'rupa` and the types in scope. Method calls on a concrete repository
/// resolve to it, so they don't box.
pub(super) fn inherent_fn(
    tr: &ItemTrait,
    m: &Method,
    ms: &TokenStream,
    visibility: &syn::Visibility,
) -> syn::Result<TokenStream> {
    let mut sig = emitted_signature(tr, m).clone();
    let span = m.item.sig.span();
    let (ok, err) = (&m.ok, &m.err);
    let rupa = lifetimes::rupa();
    let doc = format!(
        "[`{}::{}`], returning an unboxed future.",
        tr.ident, sig.ident
    );
    let error = Target::Repo.error(ms, err);

    sig.output = syn::parse_quote! {
        -> impl #ms::Future<Output = ::core::result::Result<#ok, #err>>
            + #ms::Send
            + use<#rupa, __C>
    };

    let body = match Static::of(tr, m, ms)? {
        Some(built) => built.body(Mode::Async, Target::Repo, ms, &error),
        None => {
            let (begin, complete) = per_call(m, Mode::Async, Target::Repo, ms)?;

            quote! {
                #begin
                async move { #complete.await.map_err(#error) }
            }
        }
    };

    Ok(quote_spanned! {span=>
        #[doc = #doc]
        #[allow(clippy::clone_on_copy, clippy::manual_async_fn)]
        #visibility #sig {
            #body
        }
    })
}
