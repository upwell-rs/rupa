//! Statements built once: each method whose statement doesn't depend on its
//! values keeps it in a `static` beside the trait, built on its first call
//! and rendered once per dialect; a call only binds its arguments, borrowed.
//! A write of one value binds the values it lends: an upsert's row, an
//! update's assignments and key, a delete's key. An update that leaves a
//! column unchanged builds its own statement, as its assignments differ. An
//! insert chooses by its value's type: a shape's row is bound, and a model
//! with nested rows leaves the `static` unused (`written`).
//! `<dyn Trait>::__rupa_statics()` lists them for `rupa::verify!`.

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, format_ident, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{Ident, ItemTrait, Type};

use super::written::{Once, Written, begin};
use super::{Method, Mode, Target};
use crate::query::{Crud, Signature, built_once, query_body, single_generic, value_ref};

/// A method's statement built once.
pub(super) struct Static<'a> {
    /// The `static` holding it.
    name: Ident,
    /// The `static` item.
    item: TokenStream,
    /// How a call runs it.
    kind: Kind<'a>,
}

/// How a call of a [`Static`] runs.
enum Kind<'a> {
    /// Binds its values and runs the statement. `values` are the statements
    /// that make `__values`: a `Result<&[ValueRef], KeyError>`, which only a
    /// key can fail.
    Bound { values: TokenStream },
    /// An update. `values` binds `__row`, which `row` makes: an
    /// `Option<Result<RowRefs, KeyError>>`, `None` when the value leaves a
    /// column unchanged, for which `query` is the statement such a call
    /// builds instead.
    Update {
        values: TokenStream,
        row: TokenStream,
        query: TokenStream,
    },
    /// An insert, which only a shape builds once. `begin` is the statement
    /// that makes `__query`, what a call runs, and `ok` what the method
    /// returns.
    Insert { begin: TokenStream, ok: &'a Type },
}

impl<'a> Static<'a> {
    /// The statement of `m`, a method of `tr`, built once; `None` when it is
    /// built per call (`built_once`).
    pub(super) fn of(tr: &ItemTrait, m: &'a Method, ms: &TokenStream) -> syn::Result<Option<Self>> {
        let mut sig = Signature::from_sig(&m.item.sig, &m.attr)?;

        if m.stream.is_some() {
            return Ok(None);
        }

        sig.result = m.ok.clone();

        if !built_once(&m.attr, &sig, &m.item.sig.generics) {
            return Ok(None);
        }

        let name = format_ident!("__rupa_{}_{}", tr.ident, m.item.sig.ident);

        if let Some(written) = Written::of(m, &sig)? {
            return Ok(written
                .once(ms)
                .map(|once| Self::insert(name, &m.ok, &once, ms)));
        }

        let fallback = match m.attr.crud {
            Some((Crud::Update, span)) => {
                let (param, ty) = &sig.params[0];
                let value = value_ref(param, ty);
                let row = quote_spanned!(span=> #ms::update_row::<_, _>(#value));

                Some((row, query_body(ms, &m.attr, &sig)?))
            }
            _ => None,
        };

        sig.slots = true;

        let query = query_body(ms, &m.attr, &sig)?;
        let item = item(&name, &m.ok, &query, ms);
        let key = |entity: &dyn ToTokens, span: Span| {
            let (param, ty) = &sig.params[0];
            let key = value_ref(param, ty);

            quote_spanned! {span=>
                let __key = #ms::get_key::<#entity>(#key);
                let __values = #ms::KeyRefs::slice(&__key);
            }
        };
        let values = match m.attr.crud {
            Some((Crud::Get, span)) => key(
                &single_generic(&m.ok, "Option").expect("checked by `query_body`"),
                span,
            ),
            Some((Crud::Upsert, span)) => {
                let (param, ty) = &sig.params[0];
                let value = value_ref(param, ty);
                let entity = m.attr.entity_or_inferred(span);

                quote_spanned! {span=>
                    let __row = #ms::insert_row::<#entity, _>(#value);
                    let __values = #ms::RowRefs::slice(&__row);
                }
            }
            Some((Crud::Update, _)) => quote!(let __values = #ms::RowRefs::slice(&__row);),
            Some((Crud::Delete, span)) if m.attr.filter.is_none() => match &m.attr.entity {
                Some(entity) => key(entity, span),
                None => {
                    let (param, ty) = &sig.params[0];
                    let value = value_ref(param, ty);

                    quote_spanned! {span=>
                        let __id = #ms::Entity::id(#value);
                        let __key = #ms::entity_key(#value, &__id);
                        let __values = #ms::KeyRefs::slice(&__key);
                    }
                }
            },
            _ => {
                let count = sig.params.len();
                let values = sig.params.iter().map(|(param, ty)| {
                    let value = value_ref(param, ty);

                    quote_spanned!(ty.span()=> #ms::Bind::bind(#value))
                });

                quote! {
                    let __values: [#ms::ValueRef<'_>; #count] = [#(#values),*];
                    let __values = ::core::result::Result::Ok(&__values[..]);
                }
            }
        };

        let kind = match fallback {
            Some((row, query)) => Kind::Update { values, row, query },
            None => Kind::Bound { values },
        };

        Ok(Some(Self { name, item, kind }))
    }

    /// The insert `once` with the result `ok`, whose statement the `static`
    /// `name` holds.
    fn insert(name: Ident, ok: &'a Type, once: &Once, ms: &TokenStream) -> Self {
        let Once { query, call, value } = once;
        let begin = begin(quote!(#call(#value, &#name)), ok, ms);

        Self {
            item: quote! {
                #[allow(non_upper_case_globals)]
                static #name: #ms::InsertQuery<#ok> = #query;
            },
            kind: Kind::Insert { begin, ok },
            name,
        }
    }

    /// The `static` item.
    pub(super) fn item(&self) -> &TokenStream {
        &self.item
    }

    /// The body of the method on `target`: bind the call's values and run
    /// the statement, its result in sync mode, a future of it in async mode.
    /// An update that leaves a column unchanged runs its own statement.
    pub(super) fn body(
        &self,
        mode: Mode,
        target: Target,
        ms: &TokenStream,
        error: &TokenStream,
    ) -> TokenStream {
        let Self { name, kind, .. } = self;
        let awaited = (mode == Mode::Async).then(|| quote!(.await));
        let run = match (target, mode) {
            (Target::Repo, Mode::Sync) => {
                quote!(#ms::complete_static_now(&self.0, &#name, __values))
            }
            (Target::Repo, Mode::Async) => quote!(#ms::complete_static(&self.0, &#name, __values)),
            (Target::Borrowed, Mode::Sync) => quote! {
                #ms::complete_static_dyn(#ms::RepoOn::connection(self), &#name, __values)
            },
            (Target::Borrowed, Mode::Async) => quote! {
                #ms::complete_static_dyn_awaited(#ms::RepoOn::connection(self), &#name, __values)
            },
        };
        let body = match kind {
            Kind::Insert { begin, ok } => {
                let run = target.run(mode, ms, ok);

                quote! {
                    #begin

                    #run #awaited .map_err(#error)
                }
            }
            Kind::Bound { values } => quote! {
                #values
                #run #awaited .map_err(#error)
            },
            Kind::Update { values, row, query } => {
                let complete = target.complete(mode, ms);

                quote! {
                    match #row {
                        ::core::option::Option::Some(__row) => {
                            #values
                            #run #awaited .map_err(#error)
                        }
                        ::core::option::Option::None => {
                            let __query = { #query };

                            #complete #awaited .map_err(#error)
                        }
                    }
                }
            }
        };

        match (target, mode) {
            (_, Mode::Sync) => body,
            (Target::Repo, Mode::Async) => quote!(async move { #body }),
            (Target::Borrowed, Mode::Async) => quote!(#ms::RepoFuture::new(async move { #body })),
        }
    }
}

/// The `static` `name` of a statement with the result `ok` that `query`
/// builds.
fn item(name: &Ident, ok: &Type, query: &TokenStream, ms: &TokenStream) -> TokenStream {
    quote! {
        #[allow(non_upper_case_globals)]
        static #name: #ms::StaticQuery<#ok> = {
            #[allow(clippy::clone_on_copy)]
            fn build() -> #ms::Query<#ok> {
                #query
            }

            #ms::StaticQuery::new(build)
        };
    }
}

/// `<dyn Trait>::__rupa_statics()`: each statement built once, by method
/// name, for `rupa::verify!`. An insert of a model with nested rows has none.
pub(super) fn listing(
    tr: &ItemTrait,
    statics: &[(&Method, Static<'_>)],
    ms: &TokenStream,
) -> TokenStream {
    let (trait_ident, visibility) = (&tr.ident, &tr.vis);
    let count = statics.len();
    let entries = statics.iter().map(|(m, s)| {
        let (method, name) = (m.item.sig.ident.to_string(), &s.name);
        let listed = match s.kind {
            Kind::Insert { .. } => quote!(#name.listed()),
            Kind::Bound { .. } | Kind::Update { .. } => {
                quote!(::core::option::Option::Some(&#name))
            }
        };

        quote!((#method, #listed))
    });

    quote! {
        #[allow(dead_code)]
        impl dyn #trait_ident {
            #[doc(hidden)]
            #visibility fn __rupa_statics()
                -> #ms::Vec<(&'static str, &'static dyn #ms::StaticStatement)>
            {
                let __statics: [(
                    &'static str,
                    ::core::option::Option<&'static dyn #ms::StaticStatement>,
                ); #count] = [#(#entries),*];

                #ms::listed(__statics)
            }
        }
    }
}
