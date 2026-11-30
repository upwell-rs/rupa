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
//!   A dyn-compatible trait gains `tx` too, so an injected `Arc<dyn Trait>`
//!   runs on a borrowed transaction (`RepoOn`) without allocating a
//!   repository.
//! - **Sync or async, per method.** If any query method is `async`, the
//!   repository is async: it runs on every connection, sync ones included,
//!   and its plain `fn` methods block in place. Otherwise everything is
//!   synchronous and runs on sync connections.
//! - **Errors.** Methods return `Result<R, E>`; the implementation requires
//!   `E: From<rupa::DatabaseError>`.
//!
//! Every repository is dyn-compatible by default: async methods return boxed
//! futures, so the trait works as `Arc<dyn Trait>` (which Upwell injects),
//! and `dyn Trait` can be built over any matching connection through
//! `DynRepository`. `#[repository(static_dispatch)]` opts into unboxed
//! `impl Future + Send` methods instead; such a trait is used through its
//! generated repository type, not as a trait object.
//!
//! With the `upwell` feature (which `rupa-upwell`'s `database` feature sets),
//! `#[repository(database = Primary)]` registers the repository as an Upwell
//! provider of `Arc<dyn Trait>` over the declared database `Primary`,
//! discovered at link time like a component. The generated code names
//! `::rupa_upwell`, so the application depends on `rupa-upwell` directly.
//! `database` may repeat, once per database.

use proc_macro2::TokenStream;
use quote::{ToTokens, format_ident, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{
    FnArg, ItemTrait, ReturnType, Signature as FnSignature, TraitItem, TraitItemFn, Type,
    TypeParamBound,
};

use crate::query::{QueryAttr, Signature, called_functions, query_body};

/// One `#[query]` method of the trait.
struct Method {
    item: TraitItemFn,
    attr: QueryAttr,
    is_async: bool,
    /// `R` and `E` of `Result<R, E>`.
    ok: Type,
    err: Type,
}

/// Whether the repository is sync or async: any `async` method makes the
/// whole repository async.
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

    fn of(methods: &[Method]) -> Self {
        match methods.iter().any(|m| m.is_async) {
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
fn result_parts(ty: &Type) -> Option<(Type, Type)> {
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
    /// Native, unboxed futures instead of a dyn-compatible trait.
    static_dispatch: bool,
    /// The Upwell databases the repository is provided over.
    databases: Vec<syn::Path>,
}

impl Options {
    fn parse(args: TokenStream) -> syn::Result<Self> {
        let mut options = Self::default();
        let parser = syn::meta::parser(|m| {
            if m.path.is_ident("static_dispatch") {
                options.static_dispatch = true;

                return Ok(());
            }

            if m.path.is_ident("database") {
                options.databases.push(m.value()?.parse()?);

                return Ok(());
            }

            Err(m.error(
                "unknown `repository` option; expected `static_dispatch` or `database = ..`",
            ))
        });

        syn::parse::Parser::parse2(parser, args)?;

        if let Some(database) = options.databases.first() {
            if !cfg!(feature = "upwell") {
                return Err(syn::Error::new_spanned(
                    database,
                    "`database = ..` provides the repository in an Upwell application; depend on `rupa-upwell` with its `database` feature",
                ));
            }

            if options.static_dispatch {
                return Err(syn::Error::new_spanned(
                    database,
                    "`database = ..` provides `Arc<dyn Trait>`, which a `static_dispatch` repository is not",
                ));
            }
        }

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
    let (ok, err) = result_parts(ret).ok_or_else(|| {
        syn::Error::new_spanned(
            ret,
            "a repository method returns `Result<R, E>`, with `E: From<executor error>` (e.g. `rupa::DatabaseError`)",
        )
    })?;

    Ok(Some(Method {
        is_async: f.sig.asyncness.is_some(),
        ok,
        err,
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

/// Rejects async methods without the `async` feature.
fn check_methods(methods: &[Method]) -> syn::Result<()> {
    if !cfg!(feature = "async")
        && let Some(asyncness) = methods.iter().find_map(|m| m.item.sig.asyncness)
    {
        return Err(syn::Error::new_spanned(
            asyncness,
            "async repository methods need the `async` feature of `rupa`",
        ));
    }

    Ok(())
}

/// Rewrites the trait's `async fn`s to return a future: boxed, so the trait
/// is dyn-compatible when requested, or unboxed `impl Future` by default.
fn rewrite_async_methods(
    tr: &mut ItemTrait,
    methods: &[Method],
    ms: &TokenStream,
    static_dispatch: bool,
) {
    for it in &mut tr.items {
        let TraitItem::Fn(f) = it else { continue };
        let Some(m) = methods
            .iter()
            .find(|m| m.is_async && m.item.sig.ident == f.sig.ident)
        else {
            continue;
        };
        let (ok, err) = (&m.ok, &m.err);

        f.sig.asyncness = None;
        f.sig.output = match static_dispatch {
            true => {
                syn::parse_quote!(-> impl #ms::Future<Output = ::core::result::Result<#ok, #err>> + #ms::Send)
            }
            false => {
                syn::parse_quote!(-> #ms::Pin<#ms::Box<dyn #ms::Future<Output = ::core::result::Result<#ok, #err>> + #ms::Send + '_>>)
            }
        };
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
    let errors = distinct(methods.iter().map(|m| &m.err))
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
            (Self::Repo, Mode::Sync) => quote!(#ms::now(#ms::complete(&self.0, __query))),
            (Self::Repo, Mode::Async) => quote!(#ms::complete(&self.0, __query)),
            (Self::Borrowed, Mode::Sync) => {
                quote!(#ms::complete_dyn(#ms::RepoOn::connection(self), __query))
            }
            (Self::Borrowed, Mode::Async) => {
                quote!(#ms::complete_dyn_awaited(#ms::RepoOn::connection(self), __query))
            }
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

/// The implementation of one method: build the query, then run it on the
/// repository's connection. A plain `fn` in an async repository blocks in
/// place.
fn method_impl(
    tr: &ItemTrait,
    m: &Method,
    mode: Mode,
    target: Target,
    ms: &TokenStream,
    static_dispatch: bool,
) -> syn::Result<TokenStream> {
    let mut sig = Signature::from_sig(&m.item.sig)?;
    let emitted = emitted_signature(tr, m);
    let span = m.item.sig.span();
    let complete = target.complete(mode, ms);
    let error = target.error(ms, &m.err);

    sig.result = m.ok.clone();

    let query = query_body(ms, &m.attr, &sig)?;
    let body = match (mode, m.is_async, static_dispatch) {
        (Mode::Sync, _, _) => quote!(#complete.map_err(#error)),
        (Mode::Async, false, _) => quote!(#ms::block_in_place(#complete).map_err(#error)),
        (Mode::Async, true, true) => quote!(async move { #complete.await.map_err(#error) }),
        (Mode::Async, true, false) => {
            quote!(#ms::Box::pin(async move { #complete.await.map_err(#error) }))
        }
    };

    Ok(quote_spanned! {span=>
        #[allow(clippy::clone_on_copy)]
        #emitted {
            let __query = { #query };
            #body
        }
    })
}

/// Expands `#[repository]` into the trait and its repository type.
pub fn repository(args: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let ms = quote!(::rupa::__macro_support);
    let options = Options::parse(args)?;
    let static_dispatch = options.static_dispatch;
    let mut tr: ItemTrait = syn::parse2(item)?;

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

    check_methods(&methods)?;
    rewrite_async_methods(&mut tr, &methods, &ms, static_dispatch);

    let mode = Mode::of(&methods);

    if !static_dispatch {
        add_borrowed_tx(&mut tr, mode, &ms);
    }

    let bound = mode.bound(&ms);
    let repo = format_ident!("{}Repo", tr.ident);
    let visibility = &tr.vis;
    let trait_ident = &tr.ident;
    let impl_type = quote!(#repo<__C>);
    let bounds = impl_bounds(
        &tr,
        &methods,
        &ms,
        &impl_type,
        &quote!(<__C as #ms::Connection>::Dialect),
    );
    let impl_fns = methods
        .iter()
        .map(|m| method_impl(&tr, m, mode, Target::Repo, &ms, static_dispatch))
        .collect::<syn::Result<Vec<_>>>()?;
    let borrowed = if static_dispatch {
        None
    } else {
        Some(borrowed_impl(&tr, &methods, mode, &ms)?)
    };
    let repo_doc = format!(
        "[`{trait_ident}`] over a connection `C`: a pool, a connection or a transaction, or a reference or smart pointer to one. Generated by `#[repository]`."
    );
    let dyn_repository = (!static_dispatch).then(|| {
        quote! {
            impl<__C> #ms::DynRepository<__C> for dyn #trait_ident
            where
                #repo<__C>: #trait_ident + 'static,
            {
                fn over(connection: __C) -> #ms::Arc<Self> {
                    #ms::Arc::new(#repo::new(connection))
                }
            }
        }
    });

    let transactions = mode.transactions(&ms, &repo, visibility);
    let providers = options
        .databases
        .iter()
        .map(|database| upwell_provider(trait_ident, database));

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

        impl<__C> #trait_ident for #impl_type
        where
            __C: #bound,
            #(#bounds,)*
        {
            #(#impl_fns)*
        }

        #borrowed

        #dyn_repository

        #(#providers)*
    })
}

/// Adds the provided `tx` method to a dyn-compatible trait: the trait's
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
) -> syn::Result<TokenStream> {
    let trait_ident = &tr.ident;
    let marker = mode.marker(ms);
    let impl_type = quote!(#ms::RepoOn<'__rupa, dyn #trait_ident, #marker, __D>);
    let bounds = impl_bounds(tr, methods, ms, &impl_type, &quote!(__D));
    let impl_fns = methods
        .iter()
        .map(|m| method_impl(tr, m, mode, Target::Borrowed, ms, false))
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

/// Registers `dyn #trait_ident` as an Upwell provider over the declared
/// database `database`: built from the injected database component itself.
fn upwell_provider(trait_ident: &syn::Ident, database: &syn::Path) -> TokenStream {
    let up = quote!(::rupa_upwell::__private);
    let name = format!("dyn {trait_ident}");

    quote! {
        impl #up::ProviderOf<dyn #trait_ident> for ::rupa_upwell::databases::Database<#database> {
            fn upcast(this: #up::Arc<Self>) -> #up::Arc<dyn #trait_ident> {
                <dyn #trait_ident as #up::DynRepository<#up::Arc<Self>>>::over(this)
            }
        }

        const _: () = {
            #[#up::linkme::distributed_slice(#up::PROVIDERS)]
            #[linkme(crate = #up::linkme)]
            #[allow(unsafe_code)]
            static PROVIDER: #up::ProviderDescriptor =
                ::rupa_upwell::databases::provider::<#database, dyn #trait_ident>(#name);
        };
    }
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
