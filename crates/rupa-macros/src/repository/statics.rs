//! Statements built once: each method whose statement doesn't depend on its
//! values keeps it in a `static` beside the trait, built on its first call
//! and rendered once per dialect; a call only binds its arguments, borrowed.
//! A write of one value binds the values it lends: an insert's row, an
//! update's assignments and key, a delete's key. An update that leaves a
//! column unchanged builds its own statement, as its assignments differ.
//! `<dyn Trait>::__rupa_statics()` lists them for `rupa::verify!`.

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, format_ident, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{Ident, ItemTrait};

use super::{Method, Mode, Target};
use crate::query::{Crud, Signature, built_once, query_body, single_generic, value_ref};

/// A method's statement built once.
pub(super) struct Static {
    /// The `static` holding it.
    name: Ident,
    /// The `static` item.
    item: TokenStream,
    /// Statements that bind `__values`, the call's values: a
    /// `Result<&[ValueRef], KeyError>`, which only a key can fail.
    values: TokenStream,
    /// For an update: its values (`Option<Result<RowRefs, KeyError>>`, `None`
    /// when it leaves a column unchanged) and the statement such a call
    /// builds instead.
    fallback: Option<(TokenStream, TokenStream)>,
}

impl Static {
    /// The statement of `m`, a method of `tr`, built once; `None` when it is
    /// built per call (`built_once`).
    pub(super) fn of(tr: &ItemTrait, m: &Method, ms: &TokenStream) -> syn::Result<Option<Self>> {
        let mut sig = Signature::from_sig(&m.item.sig, &m.attr)?;

        if m.stream.is_some() {
            return Ok(None);
        }

        sig.result = m.ok.clone();

        if !built_once(&m.attr, &sig, &m.item.sig.generics) {
            return Ok(None);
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
        let result = &m.ok;
        let name = format_ident!("__rupa_{}_{}", tr.ident, m.item.sig.ident);
        let item = quote! {
            #[allow(non_upper_case_globals)]
            static #name: #ms::StaticQuery<#result> = {
                #[allow(clippy::clone_on_copy)]
                fn build() -> #ms::Query<#result> {
                    #query
                }

                #ms::StaticQuery::new(build)
            };
        };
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
            Some((Crud::Insert | Crud::Upsert, span)) => {
                let (param, ty) = &sig.params[0];
                let value = value_ref(param, ty);
                let entity = match &m.attr.entity {
                    Some(entity) => quote!(#entity),
                    None => quote_spanned!(span=> _),
                };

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

        Ok(Some(Self {
            name,
            item,
            values,
            fallback,
        }))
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
        let Self {
            name,
            values,
            fallback,
            ..
        } = self;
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
        let body = match fallback {
            None => quote! {
                #values
                #run #awaited .map_err(#error)
            },
            Some((row, query)) => {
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

/// `<dyn Trait>::__rupa_statics()`: each statement built once, by method
/// name, for `rupa::verify!`.
pub(super) fn listing(
    tr: &ItemTrait,
    statics: &[(&Method, Static)],
    ms: &TokenStream,
) -> TokenStream {
    let (trait_ident, visibility) = (&tr.ident, &tr.vis);
    let count = statics.len();
    let entries = statics.iter().map(|(m, s)| {
        let (method, name) = (m.item.sig.ident.to_string(), &s.name);

        quote!((#method, &#name))
    });

    quote! {
        #[allow(dead_code)]
        impl dyn #trait_ident {
            #[doc(hidden)]
            #visibility fn __rupa_statics()
                -> [(&'static str, &'static dyn #ms::StaticStatement); #count]
            {
                [#(#entries),*]
            }
        }
    }
}
