//! Statements built once: each method whose statement doesn't depend on its
//! values keeps it in a `static` beside the trait, built on its first call
//! and rendered once per dialect; a call only binds its arguments, borrowed.
//! `<dyn Trait>::__rupa_statics()` lists them for `rupa::verify!`.

use proc_macro2::TokenStream;
use quote::{format_ident, quote, quote_spanned};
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
    /// `Result<&[ValueRef], KeyError>`, which only a lookup's key can fail.
    values: TokenStream,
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
        let values = match m.attr.crud {
            Some((Crud::Get, span)) => {
                let entity = single_generic(&m.ok, "Option").expect("checked by `query_body`");
                let (param, ty) = &sig.params[0];
                let key = value_ref(param, ty);

                quote_spanned! {span=>
                    let __key = #ms::get_key::<#entity>(#key);
                    let __values = #ms::KeyRefs::slice(&__key);
                }
            }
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

        Ok(Some(Self { name, item, values }))
    }

    /// The `static` item.
    pub(super) fn item(&self) -> &TokenStream {
        &self.item
    }

    /// The body of the method on `target`: bind the call's values and run
    /// the statement, its result in sync mode, a future of it in async mode.
    pub(super) fn body(
        &self,
        mode: Mode,
        target: Target,
        ms: &TokenStream,
        error: &TokenStream,
    ) -> TokenStream {
        let Self { name, values, .. } = self;

        match (target, mode) {
            (Target::Repo, Mode::Sync) => quote! {
                #values
                #ms::complete_static_now(&self.0, &#name, __values).map_err(#error)
            },
            (Target::Repo, Mode::Async) => quote! {
                async move {
                    #values
                    #ms::complete_static(&self.0, &#name, __values).await.map_err(#error)
                }
            },
            (Target::Borrowed, Mode::Sync) => quote! {
                #values
                #ms::complete_static_dyn(#ms::RepoOn::connection(self), &#name, __values)
                    .map_err(#error)
            },
            (Target::Borrowed, Mode::Async) => quote! {
                #ms::RepoFuture::new(async move {
                    #values
                    #ms::complete_static_dyn_awaited(#ms::RepoOn::connection(self), &#name, __values)
                        .await
                        .map_err(#error)
                })
            },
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
