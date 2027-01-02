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

mod generic;
mod implementation;
mod lifetimes;
mod statics;
mod streamed;
#[cfg(test)]
mod tests;
mod written;

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, format_ident, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{
    FnArg, Item, ItemTrait, ReturnType, Signature as FnSignature, TraitItem, TraitItemFn, Type,
    TypeParamBound,
};

use crate::query::{QueryAttr, Reader, Signature, called_functions, query_body, respan};
use statics::Static;
use written::Written;

/// One `#[query]` method of the trait.
struct Method {
    item: TraitItemFn,
    attr: QueryAttr,
    is_async: bool,
    /// How a streamed method's result is read; `None` for the rest.
    stream: Option<Reader>,
    /// `R` and `E` of `Result<R, E>`: of the items, for a streamed method.
    ok: Type,
    err: Type,
    /// `O` of a streamed method's `Result<impl Iterator<..>, O>` or
    /// `Result<impl Stream<..>, O>`: what calling or awaiting it fails with
    /// when the result can't be opened.
    opens: Option<Type>,
}

/// Whether the repository is sync or async: its methods are all `async fn`
/// or all plain `fn` (`check_methods`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Sync,
    Async,
}

impl Mode {
    /// The repository's transaction methods: `open_tx`, `commit` and
    /// `rollback`, sync or async like its queries.
    fn transactions(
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
    fn marker(self, ms: &TokenStream) -> TokenStream {
        match self {
            Self::Sync => quote!(#ms::Immediate),
            Self::Async => quote!(#ms::Awaited),
        }
    }

    /// Async when a method is `async fn`, or when every method returns
    /// `impl Stream`; sync otherwise (`check_methods` and
    /// `streamed::check_reader` reject the mixtures).
    fn of(methods: &[Method]) -> Self {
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
    fn bound(self, ms: &TokenStream) -> TokenStream {
        match self {
            Self::Sync => quote!(#ms::Connection<Mode = #ms::Immediate>),
            Self::Async => quote!(#ms::Connection + ::core::marker::Sync),
        }
    }
}

/// `R` and `E` of a `Result<R, E>` type.
pub(crate) fn result_parts(ty: &Type) -> Option<(Type, Type)> {
    let Type::Path(p) = ty else { return None };
    let last = p.path.segments.last()?;

    if last.ident != "Result" {
        return None;
    }

    let syn::PathArguments::AngleBracketed(args) = &last.arguments else {
        return None;
    };
    let mut types = args.args.iter().filter_map(|a| match a {
        syn::GenericArgument::Type(t) => Some(t.clone()),
        _ => None,
    });

    match (types.next(), types.next(), types.next()) {
        (Some(ok), Some(err), None) => Some((ok, err)),
        _ => None,
    }
}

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

/// The `#[query]` method `f`, with its attribute removed from the trait.
/// `None` for a method with a default body and no `#[query]`.
fn take_method(f: &mut TraitItemFn) -> syn::Result<Option<Method>> {
    let Some(pos) = f.attrs.iter().position(|a| a.path().is_ident("query")) else {
        if f.default.is_none() {
            return Err(syn::Error::new_spanned(
                &f.sig,
                "a repository method needs `#[query(..)]`, or a default body",
            ));
        }

        return Ok(None);
    };
    let attr: QueryAttr = f.attrs.remove(pos).parse_args()?;

    if let Some(krate) = &attr.krate {
        return Err(syn::Error::new_spanned(
            krate,
            "a repository method uses its repository's crate root; write `#[repository(crate = path)]`",
        ));
    }

    if f.default.is_some() {
        return Err(syn::Error::new_spanned(
            &f.sig,
            "a `#[query]` method must not have a body",
        ));
    }

    match f.sig.inputs.first() {
        Some(FnArg::Receiver(r)) if r.reference.is_some() && r.mutability.is_none() => {}
        _ => {
            return Err(syn::Error::new_spanned(
                &f.sig,
                "a repository query method takes `&self`; the repository holds its connection",
            ));
        }
    }
    let ReturnType::Type(_, ret) = &f.sig.output else {
        return Err(syn::Error::new_spanned(
            &f.sig,
            "a repository method returns `Result<R, E>`",
        ));
    };

    if let Some(streamed::Parts {
        reader,
        ok,
        err,
        opens,
    }) = streamed::parts(f, ret)?
    {
        return Ok(Some(Method {
            is_async: f.sig.asyncness.is_some(),
            stream: Some(reader),
            ok,
            err,
            opens,
            attr,
            item: f.clone(),
        }));
    }

    let (ok, err) = result_parts(ret).ok_or_else(|| {
        syn::Error::new_spanned(
            ret,
            "a repository method returns `Result<R, E>`, with `E: From<executor error>` (e.g. `rupa::DatabaseError`)",
        )
    })?;

    Ok(Some(Method {
        is_async: f.sig.asyncness.is_some(),
        stream: None,
        ok,
        err,
        opens: None,
        attr,
        item: f.clone(),
    }))
}

/// Every `#[query]` method of `tr`, stripping their attributes.
fn collect_methods(tr: &mut ItemTrait) -> syn::Result<Vec<Method>> {
    let mut methods = Vec::new();

    for it in &mut tr.items {
        let TraitItem::Fn(f) = it else { continue };

        methods.extend(take_method(f)?);
    }

    Ok(methods)
}

/// Rejects plain `fn` methods without the `sync` feature, async methods
/// without the `async` feature, and a plain `fn` beside an `async fn`: an
/// async repository never blocks. A streamed method may be a plain `fn`
/// in either mode (`streamed::check_reader` checks its reader).
fn check_methods(ident: &syn::Ident, methods: &[Method], mode: Mode) -> syn::Result<()> {
    if mode == Mode::Sync {
        if !cfg!(feature = "sync") {
            return Err(syn::Error::new_spanned(
                ident,
                "plain fn repositories need rupa's `sync` feature",
            ));
        }

        return Ok(());
    }

    if !cfg!(feature = "async") {
        let span = methods
            .iter()
            .find_map(|m| m.item.sig.asyncness.map(|a| a.span))
            .unwrap_or_else(|| ident.span());

        return Err(syn::Error::new(
            span,
            "async fn repositories need rupa's `async` feature",
        ));
    }

    match methods.iter().find(|m| !m.is_async && m.stream.is_none()) {
        Some(m) => Err(syn::Error::new_spanned(
            m.item.sig.fn_token,
            "an async repository takes only `async fn` methods: write `async fn`, \
             or make every method a plain `fn` for a sync repository over a sync connection",
        )),
        None => Ok(()),
    }
}

/// The names of `{Trait}Repo`'s own methods, which a query method would
/// collide with (or, on `tx`, the trait's provided method).
const RESERVED: [&str; 7] = [
    "new",
    "connection",
    "into_connection",
    "tx",
    "open_tx",
    "commit",
    "rollback",
];

/// Rejects a query method named like one of the repository type's own.
fn check_reserved(trait_ident: &syn::Ident, methods: &[Method]) -> syn::Result<()> {
    let Some(name) = methods
        .iter()
        .map(|m| &m.item.sig.ident)
        .find(|name| RESERVED.iter().any(|r| *name == r))
    else {
        return Ok(());
    };

    Err(syn::Error::new_spanned(
        name,
        format!(
            "`{name}` is reserved: `{trait_ident}Repo` has its own `{name}`; rename this query method"
        ),
    ))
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

/// What an implementation runs its queries on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    /// The generated repository's own connection.
    Repo,
    /// The borrowed `&dyn DynConnection` of a `RepoOn`.
    Borrowed,
}

impl Target {
    /// Runs `__query` on the target's connection: its result in sync mode, a
    /// future of it in async mode.
    fn complete(self, mode: Mode, ms: &TokenStream) -> TokenStream {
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
    fn run(self, mode: Mode, ms: &TokenStream, result: &Type) -> TokenStream {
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
    fn error(self, ms: &TokenStream, err: &Type) -> TokenStream {
        match self {
            Self::Repo => {
                quote!(|e| <#err as ::core::convert::From<#ms::DatabaseError>>::from(#ms::ExecError::into_error(e)))
            }
            Self::Borrowed => quote!(<#err as ::core::convert::From<#ms::DatabaseError>>::from),
        }
    }
}

/// The query-building block of `m`: its `#[query]` turned into builder calls.
fn query(m: &Method, ms: &TokenStream) -> syn::Result<TokenStream> {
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
fn per_call(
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

/// The implementation of one trait method: build the query, then run it on
/// the target's connection. On the repository type, an async method boxes
/// the future of its unboxed inherent twin (`inherent_fn`) instead. A
/// streamed method reads the target's portal (`streamed::trait_body`).
fn method_impl(
    tr: &ItemTrait,
    m: &Method,
    mode: Mode,
    target: Target,
    ms: &TokenStream,
    repo: &syn::Ident,
) -> syn::Result<TokenStream> {
    let emitted = emitted_signature(tr, m);
    let span = m.item.sig.span();

    if let Some(reader) = m.stream {
        let body = streamed::trait_body(m, reader, target, ms)?;

        return Ok(quote_spanned! {span=>
            #[allow(clippy::clone_on_copy)]
            #emitted {
                #body
            }
        });
    }

    if (mode, target) == (Mode::Async, Target::Repo) {
        let name = &emitted.ident;
        let args = Signature::from_sig(&m.item.sig, &m.attr)?
            .params
            .into_iter()
            .map(|(arg, _)| arg);
        let body = quote!(#ms::RepoFuture::new(#repo::#name(self, #(#args),*)));

        return Ok(quote_spanned! {span=>
            #emitted {
                #body
            }
        });
    }

    let error = target.error(ms, &m.err);

    if let Some(built) = Static::of(tr, m, ms)? {
        let body = built.body(mode, target, ms, &error);

        return Ok(quote_spanned! {span=>
            #emitted {
                #body
            }
        });
    }

    let (begin, complete) = per_call(m, mode, target, ms)?;
    let body = match mode {
        Mode::Sync => quote!(#complete.map_err(#error)),
        Mode::Async => {
            quote!(#ms::RepoFuture::new(async move { #complete.await.map_err(#error) }))
        }
    };

    let body = quote! {
        #begin
        #body
    };

    Ok(quote_spanned! {span=>
        #[allow(clippy::clone_on_copy)]
        #emitted {
            #body
        }
    })
}

/// The inherent twin of the async method `m` on `{Trait}Repo<__C>`: the same
/// name and parameters, returning an unboxed future that captures only
/// `'rupa` and the types in scope. Method calls on a concrete repository
/// resolve to it, so they don't box.
fn inherent_fn(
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
