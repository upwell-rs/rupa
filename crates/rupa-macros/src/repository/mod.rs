//! `#[repository]`: emits the trait as written (with `#[query]` attributes
//! removed) and one repository type, `{Trait}Repo<C>`, over any
//! [`Connection`](rupa_core::connection::Connection) `C`.
//!
//! The author decides everything visible:
//!
//! - **The connection.** `{Trait}Repo::new(c)` takes a pool, a connection or
//!   a transaction, or any `&`, `&mut`, `Box`, `Rc` or `Arc` of one, and runs
//!   every query on it. Methods take `&self`.
//! - **Transactions.** `repo.open_tx(None)` is the same repository on a new
//!   transaction (a savepoint, on a transaction), ended by its `commit` or
//!   `rollback`; `repo.tx(&tx)` is the same repository on an existing one.
//!   The trait gains `tx` too, so an injected `Arc<dyn Trait>` runs on a
//!   borrowed transaction (`RepoOn`) without allocating a repository.
//! - **Sync or async.** A repository whose query methods are all `async fn`
//!   is async: it runs on every connection, sync ones included. One whose
//!   methods are all plain `fn` is synchronous and runs on sync connections.
//!   Mixing the two is a compile error: an async repository never blocks.
//! - **Errors.** Methods return `Result<R, E>`; the implementation requires
//!   `E: From<rupa::DatabaseError>`.
//! - **Streams.** A plain `fn` returning `impl Iterator<Item = Result<T, E>>`
//!   (sync repositories) or `impl Stream<Item = Result<T, E>>` (async ones)
//!   reads its rows as the caller goes, borrowing the connection; `Vec<T>`
//!   items take `batches = ..`, `Batch<N, T>` items their `N`. A method
//!   can open the result before it is read: a sync `fn` returning
//!   `Result<impl Iterator<..>, E>` when called, an async repository's
//!   `async fn` returning `Result<impl Stream<..>, E>` or a bare
//!   `impl Stream<..>` when awaited, so errors opening it are the `Err`
//!   (or, bare, the first item). On a connection that doesn't stream
//!   (`Blocking`), the unboxed inherent method doesn't compile, and the
//!   trait's yields one `CannotStream` error (see `streamed`).
//!
//! Every repository trait is dyn-compatible: an `async fn` is declared as
//! `fn m<'rupa>(&'rupa self, ..) -> RepoFuture<'rupa, Result<R, E>>`, with
//! every elided input lifetime tied to `'rupa`, so the trait works as
//! `Arc<dyn Trait>` (which DI frameworks inject), and `dyn Trait` can be built
//! over any matching connection through `DynRepository`. `{Trait}Repo<C>`
//! also has inherent methods of the same names returning unboxed
//! `impl Future + Send`: method calls on a concrete repository pick them, so
//! only calls through the trait box their future. The names of the
//! repository type's own methods (`new`, `connection`, `into_connection`,
//! `tx`, `open_tx`, `commit`, `rollback`) are refused as query method names.
//!
//! On an `impl Trait for Type` block, `#[repository]` rewrites each `async fn`
//! into that `RepoFuture` signature, so hand-written implementations and
//! mocks write `async fn` too.
//!
//! Generated code names `::rupa`; `#[repository(crate = path)]` names `path`
//! instead, e.g. `rupa::core` for a crate that uses `rupa-core` directly.

mod body;
mod generic;
mod implementation;
mod lifetimes;
mod method;
mod mode;
mod statics;
mod streamed;
mod target;
#[cfg(test)]
mod tests;
mod written;

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, format_ident, quote};
use syn::{Item, ItemTrait, Signature as FnSignature, TraitItem, TraitItemFn, TypeParamBound};

use crate::query::called_functions;
use body::{inherent_fn, method_impl, query};
pub(crate) use method::result_parts;
use method::{Method, check_methods, check_reserved, collect_methods};
use mode::Mode;
use statics::Static;
use target::Target;

/// The options of `#[repository(..)]`.
#[derive(Default)]
struct Options {
    /// The `crate = path` the generated code names instead of `::rupa`.
    krate: Option<syn::Path>,
}

impl Options {
    fn parse(args: TokenStream) -> syn::Result<Self> {
        let mut options = Self::default();
        let parser = syn::meta::parser(|m| {
            if m.path.is_ident("static_dispatch") {
                return Err(m.error(
                    "`static_dispatch` was removed: every repository is dyn-compatible, \
                     and concrete `{Trait}Repo` values already return unboxed futures",
                ));
            }

            if m.path.is_ident("crate") {
                options.krate = Some(m.value()?.parse()?);

                return Ok(());
            }

            Err(m.error("unknown `repository` option; expected `crate = path`"))
        });

        syn::parse::Parser::parse2(parser, args)?;

        Ok(options)
    }
}

/// Rewrites the trait's `async fn`s to return a `RepoFuture` borrowing
/// `'rupa`, so the trait is dyn-compatible.
fn rewrite_async_methods(tr: &mut ItemTrait, methods: &[Method], ms: &TokenStream) {
    let rupa = lifetimes::rupa();

    for it in &mut tr.items {
        let TraitItem::Fn(f) = it else { continue };
        let Some(m) = methods
            .iter()
            .find(|m| m.is_async && m.stream.is_none() && m.item.sig.ident == f.sig.ident)
        else {
            continue;
        };
        let (ok, err) = (&m.ok, &m.err);

        f.sig.asyncness = None;
        lifetimes::unify(&mut f.sig);
        f.sig.output =
            syn::parse_quote!(-> #ms::RepoFuture<#rupa, ::core::result::Result<#ok, #err>>);
    }
}

/// `items` without repeats, compared by their tokens.
fn distinct<T: ToTokens>(items: impl IntoIterator<Item = T>) -> Vec<T> {
    let mut seen = Vec::new();
    let mut out = Vec::new();

    for item in items {
        let key = item.to_token_stream().to_string();

        if !seen.contains(&key) {
            seen.push(key);
            out.push(item);
        }
    }

    out
}

/// The where-clause of the implementation: every error type converts from
/// the executor's, and every statically gated DSL function is available on
/// its dialect. The DSL bounds sit on this impl, not on the trait, so
/// hand-written implementors are unaffected.
fn impl_bounds(
    tr: &ItemTrait,
    methods: &[Method],
    ms: &TokenStream,
    impl_type: &TokenStream,
    dialect: &TokenStream,
) -> Vec<TokenStream> {
    let errors = distinct(
        methods
            .iter()
            .flat_map(|m| [Some(&m.err), m.opens.as_ref()])
            .flatten(),
    )
    .into_iter()
    .map(|e| quote!(#e: ::core::convert::From<#ms::DatabaseError>));
    let functions = distinct(methods.iter().flat_map(|m| called_functions(&m.attr)))
        .into_iter()
        .map(|p| quote!(#p: #ms::DslAvailable<#dialect>));
    let supertraits = tr.supertraits.iter().filter_map(|b| match b {
        TypeParamBound::Trait(t) => Some(quote!(#impl_type: #t)),
        _ => None,
    });

    errors.chain(functions).chain(supertraits).collect()
}

/// The signature `m` has in the emitted trait (its `async` rewritten).
fn emitted_signature<'a>(tr: &'a ItemTrait, m: &Method) -> &'a FnSignature {
    tr.items
        .iter()
        .find_map(|it| match it {
            TraitItem::Fn(f) if f.sig.ident == m.item.sig.ident => Some(&f.sig),
            _ => None,
        })
        .expect("method is in the trait")
}

/// Expands `#[repository]`: on a trait, the trait and its repository type;
/// on an `impl Trait for Type` block, its `async fn`s rewritten.
pub fn repository(args: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let options = Options::parse(args)?;
    let ms = crate::model::macro_support(options.krate.as_ref());

    match syn::parse2(item)? {
        Item::Trait(tr) => repository_trait(tr, &ms),
        Item::Impl(item) if item.trait_.is_some() => Ok(implementation::rewrite(item, &ms)),
        Item::Impl(item) => Err(syn::Error::new_spanned(
            &item.self_ty,
            "`#[repository]` on an impl block needs a trait impl: `impl Trait for Type`",
        )),
        _ => Err(syn::Error::new(
            Span::call_site(),
            "`#[repository]` applies to a trait, or to an `impl Trait for Type` block",
        )),
    }
}

/// Expands `#[repository]` on a trait into the trait and its repository type.
fn repository_trait(mut tr: ItemTrait, ms: &TokenStream) -> syn::Result<TokenStream> {
    if !tr.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &tr.generics,
            "generic repository traits are not supported yet",
        ));
    }

    let methods = collect_methods(&mut tr)?;

    if methods.is_empty() {
        return Ok(quote!(#tr));
    }

    let mode = Mode::of(&methods);

    check_methods(&tr.ident, &methods, mode)?;
    streamed::check_reader(&methods, mode)?;
    check_reserved(&tr.ident, &methods)?;
    generic::refuse(&methods)?;
    rewrite_async_methods(&mut tr, &methods, ms);
    streamed::rewrite(&mut tr, &methods, ms);
    add_borrowed_tx(&mut tr, mode, ms);

    let bound = mode.bound(ms);
    let repo = format_ident!("{}Repo", tr.ident);
    let visibility = &tr.vis;
    let trait_ident = &tr.ident;
    let impl_type = quote!(#repo<__C>);
    let bounds = impl_bounds(
        &tr,
        &methods,
        ms,
        &impl_type,
        &quote!(<__C as #ms::Connection>::Dialect),
    );
    let impl_fns = methods
        .iter()
        .map(|m| method_impl(&tr, m, mode, Target::Repo, ms, &repo))
        .collect::<syn::Result<Vec<_>>>()?;
    let inherent_fns = methods
        .iter()
        .filter_map(|m| match (m.stream, mode) {
            (Some(reader), _) => Some(streamed::inherent_fn(&tr, m, reader, ms, visibility)),
            (None, Mode::Async) => Some(inherent_fn(&tr, m, ms, visibility)),
            (None, Mode::Sync) => None,
        })
        .collect::<syn::Result<Vec<_>>>()?;
    let inherent = (!inherent_fns.is_empty()).then(|| {
        quote! {
            #[allow(dead_code)]
            impl<__C> #impl_type
            where
                __C: #bound,
                #(#bounds,)*
            {
                #(#inherent_fns)*
            }
        }
    });
    let borrowed = borrowed_impl(&tr, &methods, mode, ms, &repo)?;
    let mut built_once = Vec::new();

    for m in &methods {
        if let Some(built) = Static::of(&tr, m, ms)? {
            built_once.push((m, built));
        }
    }

    let static_items = built_once.iter().map(|(_, built)| built.item());
    let listing = statics::listing(&tr, &built_once, ms);
    let repo_doc = format!(
        "[`{trait_ident}`] over a connection `C`: a pool, a connection or a transaction, or a reference or smart pointer to one. Generated by `#[repository]`."
    );
    let transactions = mode.transactions(ms, &repo, visibility);

    Ok(quote! {
        #tr

        #[doc = #repo_doc]
        #[derive(Debug, Clone, Copy, Default)]
        #visibility struct #repo<__C>(__C);

        impl<__C> #repo<__C> {
            /// Runs this repository's queries on `connection`.
            #visibility const fn new(connection: __C) -> Self {
                Self(connection)
            }

            /// The connection this repository runs on.
            #visibility const fn connection(&self) -> &__C {
                &self.0
            }

            /// The connection, giving up the repository.
            #visibility fn into_connection(self) -> __C {
                self.0
            }

            /// This repository on another connection, typically an open
            /// transaction: `repo.tx(&tx)`.
            #visibility fn tx<__T>(&self, connection: __T) -> #repo<__T> {
                #repo(connection)
            }
        }

        #transactions

        #inherent

        impl<__C> #trait_ident for #impl_type
        where
            __C: #bound,
            #(#bounds,)*
        {
            #(#impl_fns)*
        }

        #borrowed

        #(#static_items)*

        #listing

        impl<__C> #ms::DynRepository<__C> for dyn #trait_ident
        where
            #repo<__C>: #trait_ident + 'static,
        {
            fn over(connection: __C) -> #ms::Arc<Self> {
                #ms::Arc::new(#repo::new(connection))
            }
        }
    })
}

/// Adds the provided `tx` method to the trait: the trait's
/// queries on a borrowed connection, for trait objects.
fn add_borrowed_tx(tr: &mut ItemTrait, mode: Mode, ms: &TokenStream) {
    let trait_ident = &tr.ident;
    let marker = mode.marker(ms);
    let method: TraitItemFn = syn::parse_quote! {
        /// This repository's queries on `connection`, typically an open
        /// transaction: `repo.tx(&tx)`. It borrows the connection and
        /// leaves the repository as it is; nothing is allocated.
        fn tx<'__rupa>(
            &self,
            connection: &'__rupa dyn #ms::DynConnection<#marker>,
        ) -> #ms::RepoOn<'__rupa, dyn #trait_ident, #marker> {
            #ms::RepoOn::new(connection)
        }
    };

    tr.items.push(TraitItem::Fn(method));
}

/// The trait implemented for `RepoOn`: its queries on the borrowed
/// connection, with statically gated functions checked against the
/// `RepoOn`'s dialect parameter (the erased dialect, unless named).
fn borrowed_impl(
    tr: &ItemTrait,
    methods: &[Method],
    mode: Mode,
    ms: &TokenStream,
    repo: &syn::Ident,
) -> syn::Result<TokenStream> {
    let trait_ident = &tr.ident;
    let marker = mode.marker(ms);
    let impl_type = quote!(#ms::RepoOn<'__rupa, dyn #trait_ident, #marker, __D>);
    let bounds = impl_bounds(tr, methods, ms, &impl_type, &quote!(__D));
    let impl_fns = methods
        .iter()
        .map(|m| method_impl(tr, m, mode, Target::Borrowed, ms, repo))
        .collect::<syn::Result<Vec<_>>>()?;

    Ok(quote! {
        impl<'__rupa, __D> #trait_ident for #impl_type
        where
            __D: #ms::Dialect,
            #(#bounds,)*
        {
            #(#impl_fns)*
        }
    })
}

/// The trait with `#[query]` attributes removed, emitted alongside an error.
pub fn strip_query_attrs(item: TokenStream) -> TokenStream {
    let Ok(mut tr) = syn::parse2::<ItemTrait>(item.clone()) else {
        return item;
    };

    for it in &mut tr.items {
        if let TraitItem::Fn(f) = it {
            f.attrs.retain(|a| !a.path().is_ident("query"));
        }
    }

    quote!(#tr)
}
